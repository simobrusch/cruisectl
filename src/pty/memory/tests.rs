use std::path::Path;
use std::process::Command;

use uuid::Uuid;

use super::*;
use crate::pty::tests::fake::{has_memory_limit, script, temp_dir};

const MB: u64 = 1024 * 1024;
const MOST: Most = Most {
    each: 64 * MB,
    all: 96 * MB,
};

fn soon() -> Instant {
    Instant::now() + Duration::from_secs(5)
}

/// The real one of the user, with groups that are only for one test.
struct Real(Systemd);

impl Real {
    fn find() -> Option<Self> {
        let get = |name: &str| Some((name.to_string(), std::env::var(name).ok()?));
        let bus: Vec<_> = BUS.into_iter().filter_map(get).collect();
        let name = format!("cruisectltest{}", Uuid::new_v4().simple());
        let Some(systemd) = Systemd::find(&bus, &name) else {
            has_memory_limit(false);
            return None;
        };
        let real = Self(systemd);
        let works = find_with(&real.0, MOST, soon()).is_some();
        has_memory_limit(works).then_some(real)
    }

    fn command(&self, script: &str) -> Command {
        let group = find_with(&self.0, MOST, soon()).expect("it worked before");
        let mut command = Command::new(&group.program);
        command.args(&group.arguments);
        command.args(["/bin/sh", "-c", script]);
        command.env_clear().env("PATH", "/usr/bin:/bin");
        command.envs(group.variables);
        command
    }
}

impl Drop for Real {
    fn drop(&mut self) {
        let slice = self.0.slice();
        for order in ["stop", "revert"] {
            let order = ["--user", order, &slice];
            self.0.ask(&self.0.control, order, soon());
        }
    }
}

fn played(folder: &Path, bus: &[(&str, &str)]) -> Systemd {
    let bus = bus.iter();
    Systemd {
        run: folder.join("systemd-run"),
        control: folder.join("systemctl"),
        bus: bus.map(|(a, b)| ((*a).into(), (*b).into())).collect(),
        name: "played".into(),
        groups: folder.into(),
    }
}

#[test]
fn only_a_limit_that_counts_is_used() {
    let folder = temp_dir();
    let systemd = played(folder.path(), &[("XDG_RUNTIME_DIR", "/made/up")]);
    script(&systemd.control, "#!/bin/sh\n:\n");
    let (each, all) = (MOST.each, MOST.all);
    let right = format!("echo '{each} {all} ${{PATH}}'");
    let begun = Instant::now();
    for (body, works) in [
        (right.clone(), true),
        (format!("echo 'max {all} ${{PATH}}'"), false),
        // It has changed the command.
        (format!("echo '{each} {all} /usr/bin'"), false),
        ("echo 'no systemd' >&2; exit 1".into(), false),
        ("exec sleep 1000".into(), false),
        // Older ones don't know everything.
        (
            format!("case \"$*\" in *--expand*) exit 1;; esac; {right}"),
            true,
        ),
        (
            format!("case \"$*\" in *OOMPolicy*) exit 1;; esac; {right}"),
            true,
        ),
    ] {
        script(&systemd.run, &format!("#!/bin/sh\n{body}\n"));
        let deadline = Instant::now() + Duration::from_secs(1);
        let group = find_with(&systemd, MOST, deadline);
        assert_eq!(group.is_some(), works, "{body}");
    }
    assert!(begun.elapsed() < Duration::from_secs(20));
    // Without the way to it, nobody even asks.
    script(&systemd.run, &format!("#!/bin/sh\n{right}\n"));
    assert!(find_with(&played(folder.path(), &[]), MOST, soon()).is_none());
    let missing = played(&folder.path().join("missing"), &[("XDG_RUNTIME_DIR", "/x")]);
    assert!(find_with(&missing, MOST, soon()).is_none());
}

/// One limit is better than none.
#[test]
fn each_has_a_limit_also_if_all_together_have_none() {
    let folder = temp_dir();
    let systemd = played(folder.path(), &[("XDG_RUNTIME_DIR", "/made/up")]);
    let is_together = || {
        let group = find_with(&systemd, MOST, soon()).expect("a group");
        group.arguments.contains(&"--slice=played.slice".into())
    };
    let run = |all: &str| {
        let line = format!("echo '{} {all} ${{PATH}}'", MOST.each);
        script(&systemd.run, &format!("#!/bin/sh\n{line}\n"));
    };
    let orders = folder.path().join("orders");
    let note = format!("#!/bin/sh\necho \"$2 $3\" >>'{}'\n", orders.display());
    script(&systemd.control, &note);
    run(&MOST.all.to_string());
    assert!(is_together());
    // It has also looked for empty groups.
    let orders = std::fs::read_to_string(orders).expect("orders");
    assert_eq!(orders, "show played-*.scope\n--runtime set-property\n");
    // It took the order, but nothing came of it.
    run("max");
    assert!(!is_together());
    run(&MOST.all.to_string());
    script(&systemd.control, "#!/bin/sh\nexit 1\n");
    assert!(!is_together());
}

#[test]
fn the_parts_of_the_memory_are_known() {
    let info = "MemFree: 1 kB\nMemTotal:       32000001 kB\n";
    let expected = Most {
        each: 15_625 * MB,
        all: 23_437 * MB,
    };
    assert_eq!(Most::of(info), Some(expected));
    assert_eq!(Most::of("MemFree: 1 kB"), None);
}

/// It only takes a little more than its small limit.
#[test]
fn who_takes_too_much_is_ended() {
    let Some(real) = Real::find() else { return };
    let script = "env; echo \"${PATH}\"
         head -c 200000000 /dev/zero | tail -c 200000000 >/dev/null && echo survived";
    let output = real.command(script).output().expect("should run");
    let text = String::from_utf8(output.stdout).expect("text");
    // The system may also end the shell, so it can't tell how that ended.
    assert!(text.lines().any(|line| line == "/usr/bin:/bin"));
    assert!(!text.contains("survived"));
    for hidden in ["XDG_RUNTIME_DIR", "DBUS_", "INVOCATION_ID", "SYSTEMD_"] {
        assert!(!text.contains(hidden), "{hidden}");
    }
}

/// Each of them stays below its own limit.
#[test]
fn all_together_can_not_take_too_much() {
    let Some(real) = Real::find() else { return };
    // `tail` keeps this much, and shows it once its input ends.
    let script = "{ head -c 45000000 /dev/zero; sleep 3; } | tail -c 45000000 | wc -c";
    let one = real.command(script).output().expect("should run");
    assert_eq!(String::from_utf8_lossy(&one.stdout).trim(), "45000000");

    let start = |_| {
        let mut command = real.command(script);
        command.stdout(std::process::Stdio::piped());
        command.spawn().expect("should start")
    };
    let all = [0; 3].map(start);
    let texts = all.map(|child| child.wait_with_output().expect("it ends").stdout);
    let is_whole = |text: &Vec<u8>| text.trim_ascii() == b"45000000";
    assert!(!texts.iter().all(is_whole));
}
