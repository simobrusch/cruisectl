//! Builds the sandbox with `bwrap`.

use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use super::places::Places;
use super::{AgentHome, filter, helper, lifeline};

/// Where `bwrap` may be. A `PATH` could lead to another program.
const BWRAP: [&str; 3] = ["/usr/bin/bwrap", "/bin/bwrap", "/usr/local/bin/bwrap"];
/// The first version that has all the options we use, `--disable-userns` above all.
const NEEDED: (u32, u32) = (0, 8);
const BASH: &str = "/bin/bash";
/// How long it may take to try out the sandbox.
pub(super) const MOST_TIME: Duration = Duration::from_secs(10);
/// For each folder in memory, in bytes. Without a limit, one could fill half of
/// it, and all of them together everything.
const MEMORY: &str = "2147483648";
/// The programs of the system. Most of these are links into the first one.
pub(super) const SYSTEM: [&str; 6] = ["/usr", "/bin", "/sbin", "/lib", "/lib32", "/lib64"];
/// What programs need to know to start, to find servers and to trust them.
const SETTINGS: [&str; 27] = [
    "/etc/alternatives",
    "/etc/ca-certificates",
    "/etc/crypto-policies",
    "/etc/gai.conf",
    "/etc/group",
    "/etc/host.conf",
    "/etc/hosts",
    "/etc/inputrc",
    "/etc/ld.so.cache",
    "/etc/ld.so.conf",
    "/etc/ld.so.conf.d",
    "/etc/locale.conf",
    "/etc/localtime",
    "/etc/mime.types",
    "/etc/nsswitch.conf",
    "/etc/os-release",
    "/etc/passwd",
    "/etc/pki/ca-trust",
    "/etc/pki/tls/certs",
    "/etc/protocols",
    "/etc/resolv.conf",
    "/etc/services",
    "/etc/ssl/cert.pem",
    "/etc/ssl/certs",
    "/etc/ssl/openssl.cnf",
    "/etc/terminfo",
    "/etc/timezone",
];
/// Opens the filter and the lifeline, which are the first arguments, and closes
/// what else is open:
/// `bwrap` hands on files that this process got from whoever started it. Only
/// bash can close those with a number above 9.
const WITH_FILTER: &str = r#"exec 3<"$1" 4<"$2" || exit 1
shift 2
for file in /proc/self/fd/*; do
    fd=${file##*/}
    case $fd in
    [0-4]) ;;
    *) exec {fd}<&- ;;
    esac
done
exec "$@""#;
/// Runs inside. There, the limit only counts what is in the sandbox (since Linux
/// 5.14; before, it counts all processes of the user). It fails if less is
/// allowed already. The second is for the size of a single file, in kB.
///
/// Before anything starts, all has to end with the engine from now on. The first
/// process asks for that late, and then it gets the filter, which we have already.
/// So as soon as it has as many filters, that is done. `bwrap` does it in this
/// order in all versions since 0.8. If the engine still lives then, it can end
/// whenever it wants. If not, its end of the lifeline is closed, and a read ends
/// at once.
///
/// The wait is a read of the lifeline as well, so it takes no processor. It is over
/// after some five seconds at the latest, and then nothing starts. Older systems
/// (before Linux 5.9) don't show the filters, so nobody waits there.
pub(super) const WITH_LIMIT: &str = r#"ulimit -u 4096 2>/dev/null
ulimit -f 8388608 2>/dev/null
filters() {
    count=
    while read -r name value; do
        case $name in Seccomp_filters:) count=$value ;; esac
    done <"/proc/$1/status"
}
filters self
ours=$count
tries=0
until filters 1; [ "$count" = "$ours" ]; do
    if [ "$tries" -ge 500 ]; then
        echo "the first process of the sandbox was not ready in time, so nothing was started" >&2
        exit 1
    fi
    tries=$((tries + 1))
    read -r -t 0.01 -u 4
    [ "$?" -gt 128 ] || exit 1
done
{ : <&4; } 2>/dev/null || exit 1
read -r -t 0 -u 4 && exit 1
exec 4<&-
exec "$@""#;

/// How to start something in `bwrap`.
pub(super) struct Sandbox {
    bwrap: PathBuf,
    arguments: Vec<OsString>,
    /// What the program sees, besides the system.
    shown: Vec<PathBuf>,
}

pub(super) fn find() -> Option<PathBuf> {
    let is_linux = cfg!(target_os = "linux");
    let mut paths = BWRAP.iter().map(PathBuf::from).filter(|_| is_linux);
    paths.find(|path| path.is_file())
}

/// Why there is no sandbox if `find` finds none.
pub(super) fn missing() -> String {
    if cfg!(target_os = "linux") {
        "bubblewrap isn't installed. Install the package bubblewrap.".into()
    } else {
        "agents are not available on this system yet, only on Linux.".into()
    }
}

/// Whether agents can run here. If not, it says why. This takes a moment, so it
/// may not be called where others wait.
pub fn sandbox_works() -> Result<(), String> {
    let bwrap = find().ok_or_else(missing)?;
    Sandbox::empty(&bwrap).try_out(Instant::now() + MOST_TIME)
}

/// Whether the folder of the program and its Git folder can be changed.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Access {
    Read,
    Write,
}

impl Sandbox {
    pub fn for_agent(bwrap: &Path, places: &Places, access: Access) -> Self {
        let mut sandbox = Self::empty(bwrap);
        if let Some(home) = &places.home {
            sandbox.memory(home);
        }
        if let Some(home) = &places.agent_home {
            sandbox.show_home(home);
        }
        sandbox.open(places, access);
        sandbox
    }

    /// The terminal of whoever started us is out of reach then.
    pub fn without_terminal(&mut self) {
        self.add(["--new-session"]);
    }

    /// What isn't for all agents lies on top of the shared folder. Nothing that
    /// something is mounted on can be renamed or deleted in there.
    fn show_home(&mut self, home: &AgentHome) {
        self.show("--bind", &home.folder, &home.folder);
        for (name, path) in &home.own {
            self.bind("--bind", path, &home.folder.join(name));
        }
        for (name, file) in &home.fixed {
            self.bind("--ro-bind", file, &home.folder.join(name));
        }
        for name in &home.empty {
            self.cover(&home.folder.join(name));
        }
        for path in &home.reads {
            self.show("--ro-bind", path, path);
        }
    }

    /// Shows an empty folder there that can't be changed.
    fn cover(&mut self, path: &Path) {
        self.memory(path);
        self.add([OsStr::new("--remount-ro"), path.as_os_str()]);
    }

    /// Without the network.
    pub fn for_question(bwrap: &Path, places: &Places, access: Access) -> Self {
        let mut sandbox = Self::empty(bwrap);
        sandbox.add(["--unshare-net"]);
        sandbox.without_terminal();
        sandbox.open(places, access);
        sandbox.go_to(&places.folder);
        sandbox
    }

    /// The order counts: what comes later lies on top.
    fn open(&mut self, places: &Places, access: Access) {
        for path in &places.reads {
            self.show("--ro-bind", path, path);
        }
        let how = match access {
            Access::Read => "--ro-bind",
            Access::Write => "--bind",
        };
        self.show(how, &places.folder, &places.folder);
        if let Some(git) = &places.git {
            self.show(how, git, &places.folder.join(".git"));
        }
        // A folder that something is mounted on can't be renamed. Otherwise the
        // cover would move along, and leave its place free.
        for path in places.above_covered() {
            self.bind(how, path, path);
        }
        for path in &places.covered {
            self.cover(path);
        }
        if let Some(temp) = &places.temp {
            self.show("--bind", temp, temp);
        }
    }

    pub fn go_to(&mut self, folder: &Path) {
        self.add([OsStr::new("--chdir"), folder.as_os_str()]);
    }

    /// Only the system, without any file of the user.
    fn empty(bwrap: &Path) -> Self {
        let mut sandbox = Self {
            bwrap: bwrap.into(),
            arguments: Vec::new(),
            shown: Vec::new(),
        };
        sandbox.add(["--unshare-user", "--unshare-pid", "--unshare-ipc"]);
        sandbox.add(["--unshare-uts", "--unshare-cgroup-try"]);
        // `bwrap` only leaves rights to root, so the second is for that case.
        sandbox.add(["--disable-userns", "--cap-drop", "ALL"]);
        sandbox.add(["--die-with-parent", "--seccomp", "3"]);
        for path in SYSTEM.iter().map(Path::new) {
            match fs::read_link(path) {
                Ok(target) => sandbox.link(&target, path),
                Err(_) if path.is_dir() => sandbox.bind("--ro-bind", path, path),
                Err(_) => {}
            }
        }
        for path in SETTINGS.iter().map(Path::new) {
            sandbox.add_setting(path);
        }
        sandbox.add(["--proc", "/proc", "--dev", "/dev"]);
        sandbox.memory(Path::new("/tmp"));
        sandbox.memory(Path::new("/dev/shm"));
        sandbox
    }

    /// An empty folder that is gone at the end.
    fn memory(&mut self, path: &Path) {
        self.add(["--size", MEMORY, "--tmpfs"]);
        self.add([path]);
    }

    fn add_setting(&mut self, path: &Path) {
        let Ok(real) = path.canonicalize() else {
            return;
        };
        let is_link = fs::symlink_metadata(path).is_ok_and(|data| data.is_symlink());
        // Some programs read the name of the time zone from the link.
        if is_link && real.starts_with("/usr") {
            self.link(&real, path);
        } else {
            self.bind("--ro-bind", &real, path);
        }
    }

    fn add<T: Into<OsString>, const N: usize>(&mut self, arguments: [T; N]) {
        self.arguments.extend(arguments.map(Into::into));
    }

    fn link(&mut self, target: &Path, path: &Path) {
        self.add([
            OsStr::new("--symlink"),
            target.as_os_str(),
            path.as_os_str(),
        ]);
    }

    fn bind(&mut self, how: &str, from: &Path, to: &Path) {
        self.add([OsStr::new(how), from.as_os_str(), to.as_os_str()]);
    }

    fn show(&mut self, how: &str, from: &Path, to: &Path) {
        self.bind(how, from, to);
        self.shown.extend([from.into(), to.into()]);
    }

    /// Adds the program itself, and says under which path it is there. Nothing
    /// next to it is shown.
    pub fn show_program(&mut self, file: &Path) -> PathBuf {
        if self.sees(file) {
            return file.into();
        }
        let real = file.canonicalize().unwrap_or_else(|_| file.into());
        // A link that is there already can't be replaced, but it can be left out.
        let place = if self.holds(file) { &real } else { file };
        if !self.holds(&real) {
            self.show("--ro-bind", &real, place);
        }
        place.into()
    }

    /// Whether this file is there for the program, also if a link leads to it.
    pub fn sees(&self, file: &Path) -> bool {
        let is_there = |real: PathBuf| self.holds(file) && self.holds(&real);
        file.canonicalize().is_ok_and(is_there)
    }

    fn holds(&self, file: &Path) -> bool {
        let system = SYSTEM.iter().map(Path::new);
        let mut all = system.chain(self.shown.iter().map(PathBuf::as_path));
        all.any(|path| file.starts_with(path))
    }

    /// The program to start, with the arguments before the real program.
    pub fn command(&self) -> Result<(PathBuf, Vec<OsString>), String> {
        if !Path::new(BASH).is_file() {
            return Err(format!("{BASH} is missing. Install the package bash."));
        }
        let filter = filter::filter().map_err(|error| format!("{}.", error.kind()))?;
        let unknown = "sockets and keyrings can't be closed on this kind of processor.";
        let filter = filter.ok_or(unknown)?;
        let mut all: Vec<OsString> = ["-c", WITH_FILTER, "bash"].map(Into::into).into();
        let line = lifeline::path().map_err(|error| format!("{}.", error.kind()))?;
        all.extend([filter.into(), line.into(), self.bwrap.clone().into()]);
        all.extend(self.arguments.iter().cloned());
        // Now that everything has its place. The devices still work.
        let last = ["--remount-ro", "/dev", "--remount-ro", "/", "--"];
        let limit = [BASH, "-c", WITH_LIMIT, "bash"];
        all.extend(last.into_iter().chain(limit).map(OsString::from));
        Ok((BASH.into(), all))
    }

    /// Starts nothing in it, to see whether everything can be set up. Later, an
    /// error would only show up as text in the terminal.
    pub fn try_out(&self, deadline: Instant) -> Result<(), String> {
        self.check_version(deadline)?;
        let (file, arguments) = self.command()?;
        let mut command = bare(&file);
        command.args(arguments).args(["/bin/sh", "-c", ":"]);
        let said = run(command, deadline)?;
        if said.status.success() {
            return Ok(());
        }
        let line = said.text[1].lines().rfind(|line| !line.trim().is_empty());
        let line = line.unwrap_or("bwrap failed without a reason");
        let line = line.chars().filter(|c| !c.is_control()).take(300);
        Err(line.collect())
    }

    /// One that doesn't say its version is only tried out.
    fn check_version(&self, deadline: Instant) -> Result<(), String> {
        let mut command = bare(&self.bwrap);
        command.arg("--version");
        let said = run(command, deadline)?;
        match version(&said.text[0]) {
            Some(found) if found < NEEDED => Err(format!(
                "it needs bubblewrap {}.{} or newer, and this is {}.{}. Update the package bubblewrap.",
                NEEDED.0, NEEDED.1, found.0, found.1
            )),
            _ => Ok(()),
        }
    }
}

fn bare(program: &Path) -> Command {
    let mut command = Command::new(program);
    command.env_clear().env("PATH", "/usr/bin:/bin");
    command.env("LC_ALL", "C");
    command
}

fn run(command: Command, deadline: Instant) -> Result<helper::Said, String> {
    helper::run(command, deadline).map_err(|error| match error.kind() {
        ErrorKind::TimedOut => "bwrap took too long and was stopped.".into(),
        kind => format!("bwrap can't be run: {kind}."),
    })
}

/// The first two numbers.
fn version(text: &str) -> Option<(u32, u32)> {
    let mut numbers = text.split_whitespace().last()?.split('.');
    let mut next = || numbers.next()?.parse().ok();
    Some((next()?, next()?))
}
