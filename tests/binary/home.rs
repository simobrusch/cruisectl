//! A home folder of its own for one test, and everything that runs in it.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

use cruisectl::paths::{Folders, Paths, Profile};
use rustix::process::{Pid, Signal, kill_process};
use tempfile::TempDir;

use super::ui::Ui;

/// Far more than anything here needs, even on a busy computer.
pub const PATIENCE: Duration = Duration::from_secs(30);
const PROGRAM: &str = env!("CARGO_BIN_EXE_cruisectl");

pub struct Home {
    folder: TempDir,
    program: PathBuf,
    token: Option<String>,
}

impl Home {
    pub fn new() -> Self {
        let home = Self {
            folder: TempDir::new().expect("temp dir"),
            program: PROGRAM.into(),
            token: None,
        };
        // Checks that no engine leaves it.
        home.paths(&Profile::default());
        home
    }

    /// Everything that starts from now on has this Jira token.
    pub fn with_token(mut self, token: &str) -> Self {
        self.token = Some(token.to_string());
        self
    }

    /// Runs the program from another place.
    pub fn with_program(mut self, program: PathBuf) -> Self {
        self.program = program;
        self
    }

    pub fn path(&self) -> &Path {
        self.folder.path()
    }

    pub fn paths(&self, profile: &Profile) -> Paths {
        let folders = Folders {
            config: self.path().join(".config/cruisectl"),
            data: self.path().join(".local/share/cruisectl"),
            runtime: Some(self.path().join("run/cruisectl")),
            temp: self.path().to_path_buf(),
        };
        let uid = rustix::process::getuid().as_raw();
        let paths = Paths::in_folders(&folders, uid, profile);
        // Else the engine would go to a folder that the real one may use.
        let is_mine = paths.runtime_dir.starts_with(self.path());
        assert!(is_mine, "Set TMPDIR to a shorter path.");
        paths
    }

    /// Writes the settings of a profile and returns where.
    pub fn write_settings(&self, profile: &str, text: &str) -> PathBuf {
        let folder = self.path().join(".config/cruisectl");
        fs::create_dir_all(&folder).expect("create");
        let file = folder.join(format!("{profile}.toml"));
        fs::write(&file, text).expect("write");
        file
    }

    /// Nothing else reaches the program, so no real settings are used.
    pub fn env(&self) -> Vec<(&'static str, String)> {
        let home = self.path().display().to_string();
        let mut env = vec![
            ("XDG_RUNTIME_DIR", format!("{home}/run")),
            ("TMPDIR", home.clone()),
            ("HOME", home),
            ("TERM", "xterm-256color".to_string()),
            // Else the terminal library takes the one of the user.
            ("SHELL", "/bin/sh".to_string()),
        ];
        env.extend(self.token.clone().map(|t| ("CRUISECTL_JIRA_TOKEN", t)));
        // Where a measurement of the test coverage goes.
        let coverage = std::env::var("LLVM_PROFILE_FILE").ok();
        env.extend(coverage.map(|file| ("LLVM_PROFILE_FILE", file)));
        env
    }

    pub fn program(&self) -> &Path {
        &self.program
    }

    /// Opens the program in a terminal of 80x24.
    pub fn open(&self, args: &[&str]) -> Ui {
        self.open_sized(args, 80, 24)
    }

    pub fn open_sized(&self, args: &[&str], columns: u16, rows: u16) -> Ui {
        Ui::start(&self.program, args, &self.env(), columns, rows)
    }

    /// Runs the program without a terminal until it ends.
    pub fn run(&self, args: &[&str]) -> Output {
        Command::new(&self.program)
            .args(args)
            .env_clear()
            .envs(self.env())
            .stdin(Stdio::null())
            .output()
            .expect("should run")
    }

    /// Everything that was started here and still runs.
    pub fn running(&self) -> Vec<Pid> {
        let mine = format!("HOME={}\0", self.path().display());
        processes()
            .filter(|pid| read(*pid, "environ").contains(&mine))
            .collect()
    }

    pub fn engines(&self) -> Vec<Pid> {
        let is_engine = |pid: &Pid| read(*pid, "cmdline").contains("\0engine\0");
        self.running().into_iter().filter(is_engine).collect()
    }

    /// The only engine that runs here.
    pub fn engine(&self) -> Pid {
        let engines = self.engines();
        assert_eq!(engines.len(), 1, "one engine should run");
        engines[0]
    }

    /// The options that the engine was started with.
    pub fn engine_command(&self) -> String {
        read(self.engine(), "cmdline").replace('\0', " ")
    }

    pub fn kill_engine(&self) {
        kill_process(self.engine(), Signal::KILL).expect("should kill");
        until("the engine is gone", || self.engines().is_empty());
    }

    /// The text of all files in the data folder, logs and database.
    pub fn stored(&self) -> String {
        texts_in(&self.path().join(".local/share/cruisectl"))
    }
}

impl Drop for Home {
    /// Also runs when a test fails, so that nothing is left behind.
    fn drop(&mut self) {
        let end = Instant::now() + PATIENCE;
        while !self.running().is_empty() && Instant::now() < end {
            for pid in self.running() {
                let _ = kill_process(pid, Signal::KILL);
            }
            sleep(Duration::from_millis(5));
        }
    }
}

fn processes() -> impl Iterator<Item = Pid> {
    let entries = fs::read_dir("/proc").expect("should list processes");
    entries.filter_map(|entry| Pid::from_raw(entry.ok()?.file_name().to_str()?.parse().ok()?))
}

/// Empty for processes that have ended and for those of other users.
fn read(pid: Pid, file: &str) -> String {
    let path = format!("/proc/{}/{file}", pid.as_raw_nonzero());
    String::from_utf8_lossy(&fs::read(path).unwrap_or_default()).into_owned()
}

fn texts_in(folder: &Path) -> String {
    let entries = fs::read_dir(folder).expect("should list");
    let text = |path: PathBuf| {
        if path.is_dir() {
            texts_in(&path)
        } else {
            String::from_utf8_lossy(&fs::read(&path).unwrap_or_default()).into_owned()
        }
    };
    entries
        .map(|entry| text(entry.expect("entry").path()))
        .collect()
}

/// Checks again and again until it is true.
pub fn until(what: &str, mut condition: impl FnMut() -> bool) {
    let end = Instant::now() + PATIENCE;
    while !condition() {
        assert!(Instant::now() < end, "waited in vain: {what}");
        sleep(Duration::from_millis(10));
    }
}
