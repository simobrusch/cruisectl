//! The demo needs no network, so it must not open one. With an account, the
//! engine does.

use std::collections::HashSet;
use std::fs::{read_dir, read_link, read_to_string};
use std::io::ErrorKind;
use std::net::{TcpListener, UdpSocket};
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use rustix::process::{Pid, getpid};

use super::home::{Home, PATIENCE, until};
use super::ui::Ui;

/// The open sockets of a process, such as `socket:[4711]`. Empty if it ended.
fn sockets(pid: Pid) -> HashSet<String> {
    let files = read_dir(format!("/proc/{}/fd", pid.as_raw_nonzero()));
    let target = |file: std::io::Result<std::fs::DirEntry>| {
        let target = read_link(file.ok()?.path()).ok()?;
        Some(target.to_string_lossy().into_owned())
    };
    let targets = files.into_iter().flatten().filter_map(target);
    targets.filter(|name| name.starts_with("socket:")).collect()
}

/// The sockets of a process that are not local ones. A new network socket is in
/// no list of the system until it is used, so this looks for all the others.
fn network_sockets(pid: Pid) -> Vec<String> {
    let before = sockets(pid);
    let local = read_to_string(format!("/proc/{}/net/unix", pid.as_raw_nonzero()));
    let local: HashSet<String> = local
        .unwrap_or_default()
        .lines()
        .filter_map(|line| Some(format!("socket:[{}]", line.split_whitespace().nth(6)?)))
        .collect();
    // One that was closed in the meantime may have been a local one.
    let after = sockets(pid);
    let is_other = |socket: &String| after.contains(socket) && !local.contains(socket);
    before.into_iter().filter(is_other).collect()
}

/// Other tests of this program can have sockets of their own.
#[test]
fn network_sockets_are_found() {
    let is_found = |socket: &dyn AsRawFd| {
        let link = read_link(format!("/proc/self/fd/{}", socket.as_raw_fd()));
        let name = link.expect("a socket").to_string_lossy().into_owned();
        network_sockets(getpid()).contains(&name)
    };
    let (local, _other) = UnixStream::pair().expect("should open");
    let tcp = TcpListener::bind("127.0.0.1:0").expect("should listen");
    let udp = UdpSocket::bind("127.0.0.1:0").expect("should bind");

    assert!(is_found(&tcp));
    assert!(is_found(&udp));
    assert!(!is_found(&local));
}

/// The names that programs look for, without and with capitals.
const PROXIES: [&str; 6] = [
    "HTTPS_PROXY",
    "HTTP_PROXY",
    "ALL_PROXY",
    "https_proxy",
    "http_proxy",
    "all_proxy",
];

/// Pretends to be the way to the network. Whoever connects is noted, however
/// short it is: the system keeps the connection until someone asks for it.
struct Trap(TcpListener);

impl Trap {
    fn new() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("should listen");
        listener.set_nonblocking(true).expect("should set");
        Self(listener)
    }

    fn env(&self) -> Vec<(&'static str, String)> {
        let address = self.0.local_addr().expect("an address");
        let proxy = |name| (name, format!("http://{address}"));
        PROXIES.into_iter().map(proxy).collect()
    }

    fn caught_someone(&self) -> bool {
        match self.0.accept() {
            Ok(_) => true,
            Err(error) if error.kind() == ErrorKind::WouldBlock => false,
            Err(error) => panic!("the trap is broken: {error}"),
        }
    }
}

/// Only does something with the proxies of a trap.
#[tokio::test]
#[ignore = "is started by another test"]
async fn someone_who_uses_the_network() {
    let proxy = std::env::var("HTTPS_PROXY").unwrap_or_default();
    if !proxy.starts_with("http://127.0.0.1:") {
        return;
    }
    let client = reqwest::Client::builder().timeout(PATIENCE).build();
    let client = client.expect("should build");
    // The trap doesn't answer, so this only ends once it is gone.
    let _ = client.get("https://jira.invalid/").send().await;
}

/// Starts it in a process of its own, with these variables.
fn start_someone(env: Vec<(&'static str, String)>) -> Child {
    let test = "no_network::someone_who_uses_the_network";
    Command::new(std::env::current_exe().expect("this program"))
        .args(["--exact", test, "--ignored"])
        .env_remove("NO_PROXY")
        .env_remove("no_proxy")
        .envs(env)
        .stdout(Stdio::null())
        .spawn()
        .expect("should start")
}

/// If someone runs all ignored tests, a real proxy may be set.
#[test]
fn the_helper_uses_no_other_proxy() {
    let other = Trap(TcpListener::bind("127.0.0.2:0").expect("should listen"));
    other.0.set_nonblocking(true).expect("should set");

    let mut someone = start_someone(other.env());
    let mut caught = false;
    until("it ends or is caught", || {
        caught = other.caught_someone();
        caught || someone.try_wait().expect("should wait").is_some()
    });
    let _ = someone.kill();
    someone.wait().expect("should end");

    assert!(!caught && !other.caught_someone());
}

#[test]
fn the_trap_catches_who_uses_the_network() {
    let trap = Trap::new();
    assert!(!trap.caught_someone());
    let mut someone = start_someone(trap.env());

    until("someone is caught", || trap.caught_someone());

    let _ = someone.kill();
    someone.wait().expect("should end");
}

/// Watches the engine and the UI while the demo is used. The trap catches every
/// client that respects the proxies, and the watcher finds other sockets if they
/// are open for some milliseconds.
#[test]
fn the_demo_opens_no_network_socket() {
    let home = Home::new();
    let trap = Trap::new();
    let watch = Watch::default();

    let found = thread::scope(|scope| {
        scope.spawn(|| watch.search(&home));
        let looker = scope.spawn(|| watch.look());
        let used = scope.spawn(|| use_the_demo(&home, &trap, &watch)).join();
        // Also after a failure, or the others would never end.
        watch.done.store(true, Ordering::Relaxed);
        used.expect("the demo works");
        looker.join().expect("should look")
    });

    assert!(found.is_empty(), "{found:?}");
    assert!(!trap.caught_someone(), "someone wanted to use the network");
}

/// Whose sockets are looked at. Finding the processes can take long: the system
/// lets us wait for each one that is busy with its memory.
#[derive(Default)]
struct Watch {
    running: Mutex<Vec<Pid>>,
    /// Those whose sockets were looked at.
    seen: Mutex<HashSet<Pid>>,
    done: AtomicBool,
}

impl Watch {
    fn search(&self, home: &Home) {
        while !self.done.load(Ordering::Relaxed) {
            let running = home.running();
            *self.running.lock().expect("lock") = running;
            thread::sleep(Duration::from_millis(10));
        }
    }

    /// All network sockets that were open at some moment.
    fn look(&self) -> Vec<String> {
        let mut found = Vec::new();
        while !self.done.load(Ordering::Relaxed) {
            let running = self.running.lock().expect("lock").clone();
            found.extend(running.iter().copied().flat_map(network_sockets));
            self.seen.lock().expect("lock").extend(running);
            thread::sleep(Duration::from_micros(200));
        }
        found
    }

    fn has_seen(&self, pid: Pid) -> bool {
        self.seen.lock().expect("lock").contains(&pid)
    }
}

fn use_the_demo(home: &Home, trap: &Trap, watch: &Watch) {
    let env = [home.env(), trap.env()].concat();
    let program = Path::new(env!("CARGO_BIN_EXE_cruisectl"));
    let mut ui = Ui::start(program, &["--demo"], &env, 160, 45);
    ui.wait_for(&["DEMO", "PAY-155"]);
    // It takes a moment to find them, and the demo can be used faster than that.
    let both = [ui.pid(), home.engine()];
    until("the engine and the UI are watched", || {
        both.iter().all(|pid| watch.has_seen(*pid))
    });
    for (command, text) in [
        (":backlog", "pts"),
        (":pipelines", "Running"),
        (":agents", "Agents"),
        (":board", "In Review"),
    ] {
        ui.command(command);
        ui.wait_for(&[text]);
    }
    ui.press("L");
    ui.wait_for(&["Moved PAY-155 to In Progress."]);
    ui.press("u");
    ui.wait_for(&["Undone: moved PAY-155 to To Do."]);
    ui.press("r");
    ui.quit();
    let engine = format!("/proc/{}/environ", home.engine().as_raw_nonzero());
    let engine = read_to_string(engine).expect("should read");
    for (name, address) in trap.env() {
        assert!(engine.contains(&format!("{name}={address}\0")), "{name}");
    }
}

#[test]
fn with_an_account_the_engine_asks_jira_through_the_proxy() {
    let token = "made-up-token";
    let home = Home::new().with_token(token);
    let trap = Trap::new();
    // Names can't be this long, so the site exists nowhere.
    let site = "a".repeat(64);
    let jira =
        format!("[jira]\nsite = \"{site}.atlassian.net\"\nemail = \"a@example.com\"\nboard = 7\n");
    home.write_settings("default", &jira);
    let env = [home.env(), trap.env()].concat();
    let program = Path::new(env!("CARGO_BIN_EXE_cruisectl"));
    let ui = Ui::start(program, &[], &env, 80, 24);

    until("the engine asks", || trap.caught_someone());

    ui.wait_for(&["My work"]);
    ui.quit();
    assert!(!home.stored().contains(token));
}
