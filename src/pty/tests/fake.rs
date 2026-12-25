//! A made-up home with a repo and its clones, and what runs in it.

use std::ffi::OsString;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use rustix::process::{Pid, Signal, getpid, kill_process};
use tempfile::TempDir;
use tokio::time::{sleep, timeout};

use super::super::*;

/// Far more than anything here takes.
pub const PATIENCE: Duration = Duration::from_secs(30);
pub const SIZE: Size = Size {
    rows: 24,
    columns: 80,
};
/// Must never be seen by an agent.
pub const SECRET: &str = "made-up-secret";

/// Whether the sandbox works, so that a test can run. In CI it has to. Everywhere,
/// it has to if `bwrap` alone works: otherwise a mistake of ours would look like a
/// computer without it, and all these tests would pass.
pub fn has_sandbox() -> bool {
    let Err(reason) = sandbox_works() else {
        return true;
    };
    let is_ci = std::env::var_os("CI").is_some();
    assert!(!is_ci, "CI has to test the sandbox, but: {reason}");
    assert!(
        !plain_sandbox_works(),
        "bwrap works, but not as we use it: {reason}"
    );
    eprintln!("SKIPPED, because the sandbox doesn't work here: {reason}");
    false
}

/// Without anything of ours. Older versions don't know the option that needs 0.8.
fn plain_sandbox_works() -> bool {
    let mut bwrap = Command::new("bwrap");
    bwrap.args(["--unshare-user", "--unshare-pid", "--disable-userns"]);
    bwrap.args([
        "--ro-bind",
        "/",
        "/",
        "--proc",
        "/proc",
        "--dev",
        "/dev",
        "true",
    ]);
    bwrap.output().is_ok_and(|output| output.status.success())
}

/// Whether the systemd of the user limits the memory, `ours` with all that we ask
/// it for. If it does so alone, ours has to work as well. In CI it has to work
/// wherever systemd runs, which most containers don't have.
pub fn has_memory_limit(ours: bool) -> bool {
    if !ours {
        let mut systemd = Command::new("systemd-run");
        systemd.args(["--user", "--scope", "--quiet", "--collect"]);
        systemd.args(["-p", "MemoryMax=67108864", "/bin/sh", "-c"]);
        systemd
            .arg("IFS=: read -r _ _ path </proc/self/cgroup; cat /sys/fs/cgroup$path/memory.max");
        let output = systemd.output();
        let alone = output.is_ok_and(|output| output.stdout == b"67108864\n");
        assert!(!alone, "systemd limits the memory, but not as we ask it to");
        let is_ci = std::env::var_os("CI").is_some();
        let is_running = Path::new("/run/systemd/system").exists();
        assert!(
            !(is_ci && is_running),
            "CI has to test the limit, but systemd limits no memory"
        );
        eprintln!("SKIPPED, because systemd limits no memory here");
    }
    ours
}

/// A folder outside of `/tmp`. A sandbox has a `/tmp` of its own, which would
/// hide everything in there, also what we forgot to hide.
pub fn temp_dir() -> TempDir {
    let usual = std::env::temp_dir();
    let is_hidden = usual.starts_with("/tmp");
    let folder = if is_hidden { "/var/tmp".into() } else { usual };
    tempfile::tempdir_in(folder).expect("temp dir")
}

/// Ends a program that a test started, also if the test fails.
pub struct Other(pub std::process::Child);

impl Drop for Other {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

pub fn write(file: &Path, text: &str) {
    fs::create_dir_all(file.parent().expect("a folder")).expect("create");
    fs::write(file, text).expect("write");
}

pub fn script(file: &Path, text: &str) {
    write(file, text);
    fs::set_permissions(file, fs::Permissions::from_mode(0o755)).expect("chmod");
}

/// Everything that a program wrote, and how it ended.
pub async fn finish(running: &Running) -> (String, Ended) {
    let reading = async {
        let mut all = Vec::new();
        while let Some(piece) = running.read().await {
            all.extend(piece);
        }
        (
            String::from_utf8_lossy(&all).into_owned(),
            running.wait().await,
        )
    };
    timeout(PATIENCE, reading).await.expect("should end")
}

/// Reads until this shows up.
pub async fn read_until(running: &Running, text: &str) -> String {
    let mut all = String::new();
    let reading = async {
        while !all.contains(text) {
            let piece = running.read().await.expect("should go on");
            all.push_str(&String::from_utf8_lossy(&piece));
        }
    };
    let result = timeout(PATIENCE, reading).await;
    assert!(result.is_ok(), "{text:?} is missing in {all:?}");
    all
}

pub async fn wait_until(is_true: impl Fn() -> bool) {
    let waiting = async {
        while !is_true() {
            sleep(Duration::from_millis(10)).await;
        }
    };
    timeout(PATIENCE, waiting).await.expect("should come true");
}

pub struct Fake {
    _temp: TempDir,
    pub root: PathBuf,
    pub home: PathBuf,
    /// The user's own.
    pub repo: PathBuf,
    /// Holds the objects of all work folders.
    pub store: PathBuf,
    /// The work folder, with the Git folder that no agent may see.
    pub folder: PathBuf,
    /// The agent's own Git folder.
    pub git: PathBuf,
    /// The work folder of another agent.
    pub other: PathBuf,
    pub temp: PathBuf,
    /// The folder with the login of the agent.
    pub login: PathBuf,
}

impl Fake {
    pub fn new() -> Self {
        Self::named("a folder")
    }

    /// With this name for the work folder.
    pub fn named(name: impl AsRef<Path>) -> Self {
        let temp = temp_dir();
        let root = temp.path().canonicalize().expect("a path");
        let fake = Self {
            home: root.join("home"),
            repo: root.join("home/repo"),
            store: root.join("store"),
            folder: root.join("clones").join(name),
            git: root.join("agents/story.git"),
            other: root.join("clones/other"),
            temp: root.join("temp"),
            login: root.join("home/.agent"),
            _temp: temp,
            root,
        };
        fake.fill();
        fake
    }

    fn fill(&self) {
        fs::create_dir(&self.temp).expect("create");
        fs::create_dir(self.root.join("clones")).expect("create");
        for name in [
            ".ssh/id_ed25519",
            ".config/gh/hosts.yml",
            ".agent-other/login",
        ] {
            write(&self.home.join(name), SECRET);
        }
        write(&self.home.join(".agent/login"), "the agent's own login");
        write(
            &self.home.join(".gitconfig"),
            "[user]\nname = Sam Sample\nemail = sam@example.com\n[init]\ndefaultBranch = main\n",
        );
        write(&self.repo.join("file"), "one\n");
        self.git(&self.home, &["init", "-q", "repo"]);
        self.git(&self.repo, &["add", "."]);
        self.git(&self.repo, &["commit", "-qm", "one"]);
        self.git(&self.root, &["clone", "-q", "--bare", "home/repo", "store"]);
        for clone in [&self.folder, &self.other] {
            let mut command = self.git_command(&self.root, &["clone", "-q", "--shared"]);
            // Otherwise `--` at the start of a name would be an option.
            let command = command
                .args(["-b", "main", "--"])
                .arg(&self.store)
                .arg(clone);
            assert!(command.status().expect("git").success());
        }
        write(&self.other.join("unsaved"), SECRET);
        self.prepare_agent();
        // Only the user's own Git folder has these.
        write(&self.data().join("trusted"), SECRET);
        self.git(&self.folder, &["config", "made.up", SECRET]);
    }

    /// Makes the agent's own Git folder, with the same branch and files.
    fn prepare_agent(&self) {
        let made = self.root.join("agents/new");
        let (made, git) = (made.to_str().expect("text"), &self.git);
        let store = self.store.to_str().expect("text");
        let args = ["clone", "-q", "--shared", "-b", "main", store, made];
        self.git(&self.root, &args);
        fs::rename(self.root.join("agents/new/.git"), git).expect("move");
        fs::remove_dir_all(made).expect("remove");
        for (name, value) in [("name", "Sam Sample"), ("email", "sam@example.com")] {
            let name = format!("user.{name}");
            self.git(git, &["config", &name, value]);
        }
    }

    pub fn git_command(&self, folder: &Path, args: &[&str]) -> Command {
        let mut command = Command::new("git");
        command.args(args).current_dir(folder);
        command.env_clear().env("PATH", "/usr/bin:/bin");
        command
            .env("HOME", &self.home)
            .env("GIT_CONFIG_NOSYSTEM", "1");
        command
    }

    /// What Git says outside of the sandbox.
    pub fn git(&self, folder: &Path, args: &[&str]) -> String {
        let output = self.git_command(folder, args).output().expect("git");
        assert!(output.status.success(), "{args:?}: {output:?}");
        String::from_utf8(output.stdout).expect("text")
    }

    /// The Git folder of the user.
    pub fn data(&self) -> PathBuf {
        self.folder.join(".git")
    }

    pub fn objects(&self) -> PathBuf {
        self.store.join("objects")
    }

    pub fn agent(&self) -> Limits {
        Limits::Agent {
            folder: self.folder.clone(),
            git: self.git.clone(),
            may_write: true,
            covered: Vec::new(),
            reads: vec![self.objects()],
            home: Some(Box::new(AgentHome::new(self.login.clone()))),
            temp: self.temp.clone(),
            network: Network::default(),
        }
    }

    /// The same with a way to these hosts and this port.
    pub fn agent_with(&self, hosts: &[&str], port: Option<u16>) -> Limits {
        let mut limits = self.agent();
        if let Limits::Agent { network, .. } = &mut limits {
            network.hosts = hosts.iter().map(|host| (*host).into()).collect();
            network.local_port = port;
        }
        limits
    }

    /// A script in the work folder.
    pub fn launch(&self, script: &str, limits: Limits) -> Launch {
        Launch {
            program: "/bin/sh".into(),
            args: vec!["-c".into(), script.into()],
            folder: self.folder.clone(),
            env: self.env(),
            size: SIZE,
            limits,
        }
    }

    pub fn env(&self) -> Vec<(String, String)> {
        let home = self.home.to_str().expect("text");
        [("HOME", home), ("PATH", "/usr/bin:/bin"), ("LC_ALL", "C")]
            .map(|(name, value)| (name.into(), value.into()))
            .to_vec()
    }

    /// What this script writes as an agent.
    pub async fn as_agent(&self, script: &str) -> (String, Ended) {
        // Git would show long texts in a pager, which waits.
        let script = format!("export GIT_PAGER=cat; {script}");
        let running = start(self.launch(&script, self.agent())).expect("should start");
        finish(&running).await
    }

    /// A question of the engine about the work folder.
    pub fn question<'a>(
        &self,
        program: &str,
        args: impl IntoIterator<Item = &'a &'a str>,
    ) -> Question {
        Question {
            program: program.into(),
            args: args.into_iter().map(OsString::from).collect(),
            env: Vec::new(),
            folder: self.folder.clone(),
            git: Some(self.git.clone()),
            reads: vec![self.objects()],
            may_write: false,
            input: Vec::new(),
            most_output: 1024 * 1024,
            most_time: PATIENCE,
        }
    }

    /// Why an agent isn't started.
    pub fn refusal(&self) -> StartError {
        let result = start(self.launch("echo started", self.agent()));
        result.err().expect("should be refused")
    }
}

/// A shell in a folder of its own.
pub struct Shell {
    pub folder: TempDir,
}

impl Shell {
    pub fn new() -> Self {
        Self { folder: temp_dir() }
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.folder.path().join(name)
    }

    pub fn launch(&self, script: &str) -> Launch {
        Launch {
            program: "/bin/sh".into(),
            args: vec!["-c".into(), script.into()],
            folder: self.folder.path().into(),
            env: vec![
                ("PATH".into(), "/usr/bin:/bin".into()),
                // A language passes our list.
                ("LC_NAME".into(), self.folder.path().display().to_string()),
            ],
            size: SIZE,
            limits: Limits::CleanUpOnly {
                in_work_folder: false,
            },
        }
    }

    pub fn start(&self, script: &str) -> Running {
        start(self.launch(script)).expect("should start")
    }

    /// The processes of this shell, also those that it detached.
    pub fn all(&self) -> Vec<u32> {
        with_variable(&format!("LC_NAME={}", self.folder.path().display()))
    }
}

/// Ends what the shell detached.
impl Drop for Shell {
    fn drop(&mut self) {
        for id in self.all() {
            let id = i32::try_from(id).ok().and_then(Pid::from_raw);
            let id = id.filter(|id| *id != Pid::INIT && *id != getpid());
            let _ = id.map(|id| kill_process(id, Signal::KILL));
        }
    }
}

/// The numbers of all processes with this variable.
pub fn with_variable(variable: &str) -> Vec<u32> {
    let entries = fs::read_dir("/proc").expect("Linux");
    let ids = entries.filter_map(|entry| entry.ok()?.file_name().to_str()?.parse().ok());
    ids.filter(|id: &u32| {
        let all = fs::read(format!("/proc/{id}/environ")).unwrap_or_default();
        all.split(|byte| *byte == 0)
            .any(|one| one == variable.as_bytes())
    })
    .collect()
}
