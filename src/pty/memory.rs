//! Limits the memory of an agent with all its children, where systemd can do
//! that for the user. A limit for each process would not help: some programs
//! reserve far more than they use, and an agent can start many.

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use super::environment::Variables;
use super::helper;

/// A `PATH` could lead to another program.
const SYSTEMD_RUN: [&str; 2] = ["/usr/bin/systemd-run", "/bin/systemd-run"];
/// The way to the systemd of the user.
const BUS: [&str; 2] = ["XDG_RUNTIME_DIR", "DBUS_SESSION_BUS_ADDRESS"];
/// What systemd adds itself.
const ADDED: [&str; 2] = ["INVOCATION_ID", "SYSTEMD_EXEC_PID"];
/// How long systemd may take to answer.
const MOST_TIME: Duration = Duration::from_secs(5);
/// Says which limit counts for this process, and its argument. On some computers
/// systemd takes the order, but may not limit anything.
const SHOW: &str = r#"IFS=: read -r _ _ path </proc/self/cgroup &&
read -r most <"/sys/fs/cgroup$path/memory.max" && echo "$most $1""#;
/// Newer versions put values in the place of variables, also in our scripts. This
/// has to arrive as it is.
const UNTOUCHED: &str = "${PATH}";

/// How to start something in a group with a limit.
pub(super) struct Group {
    pub program: PathBuf,
    /// The real program follows.
    pub arguments: Vec<OsString>,
    /// The way to systemd. The real program doesn't get it.
    pub variables: Variables,
}

/// The variables that lead to systemd.
pub(super) fn bus(env: &[(String, String)]) -> Variables {
    let is_part = |(name, _): &&(String, String)| BUS.contains(&name.as_str());
    env.iter().filter(is_part).cloned().collect()
}

/// A group that may take half of the computer's memory. `None` if that doesn't
/// work here. This asks systemd, so it takes a moment.
pub(super) fn group(bus: &[(String, String)]) -> Option<Group> {
    let mut programs = SYSTEMD_RUN.iter().map(Path::new);
    let program = programs.find(|program| program.is_file())?;
    let info = fs::read_to_string("/proc/meminfo").ok()?;
    find_with(program, bus, half(&info)?, Instant::now() + MOST_TIME)
}

/// Of all the memory, in bytes.
fn half(info: &str) -> Option<u64> {
    let mut lines = info.lines();
    let all = lines.find_map(|line| line.strip_prefix("MemTotal:"))?;
    let all: u64 = all.trim().strip_suffix(" kB")?.parse().ok()?;
    // In whole MB, since the system rounds to its pages.
    Some(all / 2 / 1024 * 1024 * 1024)
}

fn find_with(
    program: &Path,
    bus: &[(String, String)],
    most: u64,
    deadline: Instant,
) -> Option<Group> {
    if bus.is_empty() {
        return None;
    }
    // Without the first, it would change our commands. Without the second, one
    // greedy test would surely end the agent as well. Older versions don't know
    // them.
    let others_go_on = ["-p", "OOMPolicy=continue"];
    let new = ["--expand-environment=no", others_go_on[0], others_go_on[1]];
    let choices = [&new[..], &others_go_on, &[]];
    let mut groups = choices.into_iter().map(|more| Group {
        program: program.into(),
        arguments: arguments(most, more),
        variables: bus.to_vec(),
    });
    groups.find(|group| works(group, most, deadline))
}

fn arguments(most: u64, more: &[&str]) -> Vec<OsString> {
    let most = format!("MemoryMax={most}");
    let mut all = vec!["--user", "--scope", "--quiet", "--collect"];
    // Otherwise it would show the whole command.
    all.extend(["--description=cruisectl agent", "-p", &most]);
    all.extend(["-p", "MemorySwapMax=0"]);
    all.extend(more);
    all.extend(["--", "/usr/bin/env"]);
    for name in BUS.iter().chain(&ADDED) {
        all.extend(["-u", name]);
    }
    all.into_iter().map(OsString::from).collect()
}

fn works(group: &Group, most: u64, deadline: Instant) -> bool {
    let mut command = Command::new(&group.program);
    command.args(&group.arguments);
    command.args(["/bin/sh", "-c", SHOW, "sh", UNTOUCHED]);
    command.env_clear().env("PATH", "/usr/bin:/bin");
    command.envs(group.variables.iter().cloned());
    let said = helper::run(command, deadline);
    let expected = format!("{most} {UNTOUCHED}");
    said.is_ok_and(|said| said.status.success() && said.text[0].trim() == expected)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pty::tests::fake::{script, temp_dir};

    const MOST: u64 = 64 * 1024 * 1024;

    fn soon() -> Instant {
        Instant::now() + Duration::from_secs(5)
    }

    /// The way to the real one, if there is one.
    fn real_bus() -> Vec<(String, String)> {
        let names = ["XDG_RUNTIME_DIR", "DBUS_SESSION_BUS_ADDRESS"];
        let get = |name: &str| Some((name.to_string(), std::env::var(name).ok()?));
        names.into_iter().filter_map(get).collect()
    }

    #[test]
    fn only_a_limit_that_counts_is_used() {
        let folder = temp_dir();
        let program = folder.path().join("systemd-run");
        let env = [("XDG_RUNTIME_DIR".to_string(), "/made/up".to_string())];
        let right = format!("echo '{MOST} ${{PATH}}'");
        let begun = Instant::now();
        for (body, works) in [
            (right.clone(), true),
            ("echo 'max ${PATH}'".into(), false),
            // It has changed the command.
            (format!("echo '{MOST} /usr/bin'"), false),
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
            script(&program, &format!("#!/bin/sh\n{body}\n"));
            let deadline = Instant::now() + Duration::from_secs(1);
            let group = find_with(&program, &env, MOST, deadline);
            assert_eq!(group.is_some(), works, "{body}");
        }
        assert!(begun.elapsed() < Duration::from_secs(20));
        // Without the way to it, nobody even asks.
        script(&program, &format!("#!/bin/sh\n{right}\n"));
        assert!(find_with(&program, &[], MOST, soon()).is_none());
        let missing = folder.path().join("missing");
        assert!(find_with(&missing, &env, MOST, soon()).is_none());
    }

    #[test]
    fn half_of_the_memory_is_known() {
        let info = "MemFree: 1 kB\nMemTotal:       32000001 kB\n";
        assert_eq!(half(info), Some(15_625 * 1024 * 1024));
        assert_eq!(half("MemFree: 1 kB"), None);
    }

    /// It only takes a little more than its small limit.
    #[test]
    fn who_takes_too_much_is_ended() {
        let program = Path::new("/usr/bin/systemd-run");
        let Some(group) = find_with(program, &real_bus(), MOST, soon()) else {
            eprintln!("SKIPPED, because systemd limits no memory here");
            return;
        };
        let script = "env; echo \"${PATH}\"
             head -c 200000000 /dev/zero | tail -c 200000000 >/dev/null && echo survived";
        let mut command = Command::new(&group.program);
        command
            .args(&group.arguments)
            .args(["/bin/sh", "-c", script]);
        command.env_clear().env("PATH", "/usr/bin:/bin");
        let output = command.envs(group.variables).output().expect("should run");
        let text = String::from_utf8(output.stdout).expect("text");
        // The system may also end the shell, so it can't tell how that ended.
        assert!(text.lines().any(|line| line == "/usr/bin:/bin"));
        assert!(!text.contains("survived"));
        for hidden in ["XDG_RUNTIME_DIR", "DBUS_", "INVOCATION_ID", "SYSTEMD_"] {
            assert!(!text.contains(hidden), "{hidden}");
        }
    }
}
