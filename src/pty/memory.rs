//! Limits the memory of an agent with all its children, where systemd can do
//! that for the user. A limit for each process would not help: some programs
//! reserve far more than they use, and an agent can start many.

use std::ffi::OsString;
use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use super::environment::Variables;
use super::systemd::Systemd;

/// What the names of our groups begin with.
const NAME: &str = "cruisectl";
/// The way to the systemd of the user.
const BUS: [&str; 2] = ["XDG_RUNTIME_DIR", "DBUS_SESSION_BUS_ADDRESS"];
/// What systemd adds itself.
const ADDED: [&str; 2] = ["INVOCATION_ID", "SYSTEMD_EXEC_PID"];
/// How long systemd may take to answer.
const MOST_TIME: Duration = Duration::from_secs(5);
/// Says which limits count for this process and for the group around its own, and
/// then its argument. On some computers systemd takes the order, but may not limit
/// anything.
const SHOW: &str = r#"IFS=: read -r _ _ path </proc/self/cgroup &&
read -r most <"/sys/fs/cgroup$path/memory.max" &&
read -r all <"/sys/fs/cgroup${path%/*}/memory.max" && echo "$most $all $1""#;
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

/// How much memory may be taken, in bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Most {
    /// By one agent with all its children.
    each: u64,
    /// By all agents together, also those of another engine.
    all: u64,
}

impl Most {
    /// Half of the computer's memory for one, and three quarters for all, so that
    /// the user can still work.
    fn of(info: &str) -> Option<Self> {
        let mut lines = info.lines();
        let all = lines.find_map(|line| line.strip_prefix("MemTotal:"))?;
        let all: u64 = all.trim().strip_suffix(" kB")?.parse().ok()?;
        // In whole MB, since the system rounds to its pages.
        let part = |kb: u64| kb / 1024 * 1024 * 1024;
        Some(Self {
            each: part(all / 2),
            all: part(all / 4 * 3),
        })
    }
}

/// The variables that lead to systemd.
pub(super) fn bus(env: &[(String, String)]) -> Variables {
    let is_part = |(name, _): &&(String, String)| BUS.contains(&name.as_str());
    env.iter().filter(is_part).cloned().collect()
}

/// A group that may take only a part of the computer's memory. `None` if that
/// doesn't work here. This asks systemd, so it takes a moment.
pub(super) fn group(bus: &[(String, String)]) -> Option<Group> {
    let info = fs::read_to_string("/proc/meminfo").ok()?;
    let systemd = Systemd::find(bus, NAME)?;
    find_with(&systemd, Most::of(&info)?, Instant::now() + MOST_TIME)
}

fn find_with(systemd: &Systemd, most: Most, deadline: Instant) -> Option<Group> {
    if systemd.bus.is_empty() {
        return None;
    }
    systemd.tidy(deadline);
    let has_limit = systemd.limit_all(most.all, deadline);
    let together = has_limit.then(|| choose(systemd, most, true, deadline));
    together.flatten().or_else(|| {
        let group = choose(systemd, most, false, deadline)?;
        tracing::warn!("nothing limits the memory of all agents together");
        Some(group)
    })
}

/// The first way that works.
fn choose(systemd: &Systemd, most: Most, together: bool, deadline: Instant) -> Option<Group> {
    // Without the first, it would change our commands. Without the second, one
    // greedy test would surely end the agent as well. Older versions don't know
    // them.
    let others_go_on = ["-p", "OOMPolicy=continue"];
    let new = ["--expand-environment=no", others_go_on[0], others_go_on[1]];
    let mut choices = [&new[..], &others_go_on, &[]].into_iter();
    let more = choices.find(|more| {
        // It has a group of its own, since its name may be there for a moment.
        let mut order = arguments(systemd, most, together, more);
        order.extend(["/bin/sh", "-c", SHOW, "sh", UNTOUCHED].map(Into::into));
        let said = systemd.ask(&systemd.run, order, deadline);
        said.is_some_and(|said| counts(&said, most, together))
    })?;
    Some(Group {
        program: systemd.run.clone(),
        arguments: arguments(systemd, most, together, more),
        variables: systemd.bus.clone(),
    })
}

/// Whether both limits are there, and nothing has changed the command.
fn counts(said: &str, most: Most, together: bool) -> bool {
    let mut words = said.split_whitespace();
    let each = words.next() == Some(&most.each.to_string());
    let all = words.next() == Some(&most.all.to_string());
    each && (all || !together) && words.eq([UNTOUCHED])
}

fn arguments(systemd: &Systemd, most: Most, together: bool, more: &[&str]) -> Vec<OsString> {
    let unit = format!("--unit={}", systemd.scope());
    let slice = format!("--slice={}", systemd.slice());
    let most = format!("MemoryMax={}", most.each);
    let mut all = vec!["--user", "--scope", "--quiet", "--collect", &unit];
    if together {
        all.push(&slice);
    }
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

#[cfg(test)]
mod tests;
