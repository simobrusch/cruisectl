//! A home folder and a runtime folder for one test, and the engines in them.

use std::fs::{self, Permissions};
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::PathBuf;
use std::process::{Output, Stdio};
use std::time::{Duration, Instant};

use cruisectl::domain::{Action, Snapshot, StatusId, StoryKey};
use cruisectl::paths::{Folders, Paths, Profile};
use cruisectl::protocol::{ActionOutcome, ToEngine, ToUi};
use cruisectl::ui::client::{Client, ClientError, connect_or_start};
use rustix::process::{Pid, Signal, kill_process};
use tempfile::TempDir;
use tokio::process::Command;
use tokio::time::timeout;

/// Far more than anything here needs, even on a busy computer.
pub const PATIENCE: Duration = Duration::from_secs(30);

pub struct World {
    home: TempDir,
    pub paths: Paths,
    pub program: PathBuf,
}

impl World {
    pub fn demo() -> Self {
        Self::new(&Profile::demo())
    }

    pub fn new(profile: &Profile) -> Self {
        let home = TempDir::new().expect("temp dir");
        let script = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/engine/start.sh");
        for name in ["start", "start-elsewhere"] {
            symlink(script, home.path().join(name)).expect("link");
        }
        let shell = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/engine/shell.sh");
        symlink(shell, home.path().join("shell")).expect("link");
        let binary = env!("CARGO_BIN_EXE_cruisectl");
        symlink(binary, home.path().join("cruisectl")).expect("link");
        let runtime = Some(home.path().join("run/cruisectl"));
        let paths = Self::paths_in(&home, runtime, profile);
        let program = home.path().join("start");
        Self {
            home,
            paths,
            program,
        }
    }

    fn paths_in(home: &TempDir, runtime: Option<PathBuf>, profile: &Profile) -> Paths {
        let folders = Folders {
            config: home.path().join(".config/cruisectl"),
            data: home.path().join(".local/share/cruisectl"),
            runtime,
            temp: home.path().to_path_buf(),
        };
        let uid = rustix::process::getuid().as_raw();
        let paths = Paths::in_folders(&folders, uid, profile);
        // Else the engine would go to a folder that the real one may use.
        let is_mine = paths.runtime_dir.starts_with(home.path());
        assert!(is_mine, "Set TMPDIR to a shorter path.");
        paths
    }

    /// The same home, but without `XDG_RUNTIME_DIR`, as in a cron job.
    pub fn elsewhere(&self) -> (PathBuf, Paths) {
        let program = self.home.path().join("start-elsewhere");
        (
            program,
            Self::paths_in(&self.home, None, &self.paths.profile),
        )
    }

    /// From now on, everything starts from there.
    pub fn go_elsewhere(&mut self) {
        (self.program, self.paths) = self.elsewhere();
    }

    /// Deletes the runtime folder for good, as some systems do at a logout.
    pub fn log_out(&self) {
        let runtime = self.home.path().join("run");
        let folder = runtime.join("cruisectl");
        fs::create_dir_all(&folder).expect("create");
        fs::remove_dir_all(folder).expect("remove");
        fs::set_permissions(&runtime, Permissions::from_mode(0o500)).expect("chmod");
    }

    /// Makes the runtime folder possible again.
    pub fn log_in(&self) {
        let runtime = self.home.path().join("run");
        fs::set_permissions(&runtime, Permissions::from_mode(0o700)).expect("chmod");
    }

    /// See `start.sh`.
    pub fn switch_on(&self, switch: &str) {
        fs::write(self.home.path().join(switch), "").expect("write");
    }

    pub fn switch_off(&self, switch: &str) {
        fs::remove_file(self.home.path().join(switch)).expect("remove");
    }

    /// The engines that start from now on have this Jira token.
    pub fn set_token(&self, token: &str) {
        fs::write(self.home.path().join("token"), token).expect("write");
    }

    fn is_demo(&self) -> bool {
        self.paths.profile == Profile::demo()
    }

    pub async fn try_connect(&self) -> Result<Client, ClientError> {
        connect_or_start(&self.program, &self.paths, self.is_demo()).await
    }

    /// Starts the engine if needed.
    pub async fn connect(&self) -> Client {
        self.try_connect().await.expect("should connect")
    }

    /// Runs the program without a terminal until it ends.
    pub async fn run(&self, args: &[&str]) -> Output {
        let output = Command::new(&self.program)
            .args(args)
            .stdin(Stdio::null())
            .output();
        let output = timeout(PATIENCE, output).await;
        output.expect("should end").expect("should run")
    }

    /// The process IDs of everything that was started here, one per line.
    fn started(&self) -> String {
        fs::read_to_string(self.home.path().join("started")).unwrap_or_default()
    }

    pub fn starts(&self) -> usize {
        self.started().lines().count()
    }

    /// The engines and other programs that were started here and still run.
    pub fn running(&self) -> Vec<Pid> {
        self.started()
            .lines()
            .filter(|pid| self.is_ours(pid))
            .filter_map(|pid| Pid::from_raw(pid.parse().ok()?))
            .collect()
    }

    /// An engine lets go of its lock and says goodbye before its process ends. So
    /// for a moment after a stop, it still runs and can still write to its log.
    pub async fn until_ended(&self) {
        until("the engine ends", || self.running().is_empty()).await;
    }

    /// The number may belong to another process by now. An ended process that
    /// nobody has waited for has no command line.
    fn is_ours(&self, pid: &str) -> bool {
        let command = fs::read(format!("/proc/{pid}/cmdline")).unwrap_or_default();
        let home = self.home.path().to_string_lossy();
        String::from_utf8_lossy(&command).contains(&*home)
    }

    pub fn signal(&self, signal: Signal) {
        let running = self.running();
        assert_eq!(running.len(), 1, "one engine should run");
        kill_process(running[0], signal).expect("should signal");
    }

    pub fn log(&self) -> String {
        let files = fs::read_dir(&self.paths.log_dir).expect("log folder");
        files
            .map(|file| fs::read_to_string(file.expect("entry").path()).expect("log"))
            .collect()
    }
}

impl Drop for World {
    /// Also runs when a test fails, so that no engine is left behind.
    fn drop(&mut self) {
        let end = Instant::now() + Duration::from_secs(5);
        while !self.running().is_empty() && Instant::now() < end {
            for pid in self.running() {
                let _ = kill_process(pid, Signal::KILL);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

/// Checks again and again until it is true.
pub async fn until(what: &str, condition: impl Fn() -> bool) {
    let check = async {
        while !condition() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    timeout(PATIENCE, check).await.expect(what);
}

/// Reads on until a message fits. The limit is for all of it, since a snapshot
/// comes with every sync.
pub async fn find<T>(client: &mut Client, fits: impl Fn(ToUi) -> Option<T>) -> T {
    let reading = async {
        loop {
            let message = client.next().await.expect("should stay connected");
            if let Some(found) = fits(message) {
                return found;
            }
        }
    };
    timeout(PATIENCE, reading).await.expect("should come")
}

pub async fn snapshot(client: &mut Client, fits: impl Fn(&Snapshot) -> bool) -> Snapshot {
    let fitting = |message| match message {
        ToUi::Snapshot(snapshot) if fits(&snapshot) => Some(*snapshot),
        _ => None,
    };
    find(client, fitting).await
}

/// Sends an action and waits for its outcome.
pub async fn act(client: &mut Client, number: u64, action: Action) -> ActionOutcome {
    let message = ToEngine::Act {
        id: number,
        account: None,
        action,
        confirmed: true,
    };
    client.send(message).expect("should send");
    let of_it = |message| match message {
        ToUi::Outcome { id, outcome } if id == number => Some(outcome),
        _ => None,
    };
    find(client, of_it).await
}

/// Whether the engine says goodbye before the connection ends.
pub async fn says_bye(client: &mut Client) -> bool {
    let reading = async {
        let mut last = None;
        while let Some(message) = client.next().await {
            last = Some(message);
        }
        last == Some(ToUi::Bye)
    };
    timeout(PATIENCE, reading).await.expect("should end")
}

pub fn move_story(key: &str, to: &str) -> Action {
    let id = to.to_lowercase().replace(' ', "-");
    Action::move_story(StoryKey(key.into()), StatusId(id))
}

pub fn column<'a>(snapshot: &'a Snapshot, key: &str) -> Option<&'a str> {
    let story = snapshot.stories.iter().find(|story| story.key.0 == key)?;
    Some(&story.status.name)
}
