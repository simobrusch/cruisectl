//! Runs Git so that it sees the Git folder of one agent and nothing else of the
//! user.
//!
//! An agent can put links into its Git folder. Out here they could lead to
//! other repos; in the sandbox they lead nowhere.

use std::ffi::OsStr;
use std::fmt::Debug;
use std::fs;
use std::path::{Path, PathBuf};

use tokio::process::Command;

/// Where `bwrap` may be. A `PATH` could lead to another program.
const BWRAP: [&str; 3] = ["/usr/bin/bwrap", "/bin/bwrap", "/usr/local/bin/bwrap"];
/// The programs of the system and what they need. Nix keeps all in the last.
const SYSTEM: [&str; 8] = [
    "/usr",
    "/bin",
    "/sbin",
    "/lib",
    "/lib32",
    "/lib64",
    "/etc/ld.so.cache",
    "/nix/store",
];

/// An agent can write a small file that takes all memory to read. This is 4 GB,
/// and it doesn't count the files that Git opens.
const WITH_LIMIT: &str = r#"ulimit -d 4194304 2>/dev/null; exec "$0" "$@""#;

/// What a command sees, besides the programs of the system. It can't change
/// any of it.
#[derive(Clone, Debug, Default)]
pub(super) struct View {
    /// The command starts in this one.
    pub folder: PathBuf,
    pub others: Vec<PathBuf>,
}

pub(super) trait Inside: Debug + Send + Sync {
    /// The program without its arguments, which the caller adds.
    fn command(&self, program: &Path, view: &View) -> Command;
}

#[derive(Debug)]
pub(super) struct Bubblewrap {
    bwrap: PathBuf,
    /// Parts of Git that are not with the programs of the system.
    git: Vec<PathBuf>,
}

impl Bubblewrap {
    /// `None` if it isn't installed. Whether it works is only known after a try.
    pub fn find(git: Vec<PathBuf>) -> Option<Self> {
        let bwrap = BWRAP
            .iter()
            .map(PathBuf::from)
            .find(|path| path.is_file())?;
        let is_apart = |path: &PathBuf| !path.starts_with("/usr");
        Some(Self {
            bwrap,
            git: git.into_iter().filter(is_apart).collect(),
        })
    }
}

impl Inside for Bubblewrap {
    fn command(&self, program: &Path, view: &View) -> Command {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", WITH_LIMIT]).arg(&self.bwrap);
        command.current_dir("/");
        command.args(["--unshare-all", "--die-with-parent", "--new-session"]);
        command.args(["--cap-drop", "ALL"]);
        for path in SYSTEM.iter().map(Path::new) {
            match fs::read_link(path) {
                Ok(target) => add(&mut command, "--symlink", &target, path),
                Err(_) => add(&mut command, "--ro-bind-try", path, path),
            }
        }
        command.args(["--proc", "/proc", "--dev", "/dev", "--tmpfs", "/tmp"]);
        let shown = self.git.iter().chain(&view.others);
        for path in shown.chain([&view.folder]) {
            add(&mut command, "--ro-bind", path, path);
        }
        command.arg("--chdir").arg(&view.folder);
        command.args(["--remount-ro", "/", "--"]).arg(program);
        command
    }
}

fn add(command: &mut Command, how: &str, from: &Path, to: &Path) {
    command.args([OsStr::new(how), from.as_os_str(), to.as_os_str()]);
}
