//! Ends what an engine left that was killed in the middle of a start.
//!
//! If the outer process of `bwrap` ends before it has told the inner one to go on,
//! that one waits for ever. It never starts anything, but nobody ends it either. So
//! everything in a sandbox carries the name of its engine, and the next engine looks
//! for those whose engine is gone.
//!
//! What an agent does with the variable harms only itself: it can be in the
//! variables of its own processes and in no others.

use std::fs;
use std::os::unix::fs::MetadataExt;
use std::thread;
use std::time::Duration;

use rustix::io::Errno;
use rustix::process::{Pid, Signal, geteuid, test_kill_process};
use uuid::Uuid;

use crate::family::{Process, processes};

/// Everything in a sandbox inherits this variable, so it can be found. A shell
/// doesn't get it: an engine that is started in one is none of its children.
pub(super) const VARIABLE: &str = "CRUISECTL_SESSION";
/// How often to look, since a process has no variables for a moment when it becomes
/// another program.
const LOOKS: usize = 20;
const PAUSE: Duration = Duration::from_millis(100);

/// A value for the variable that nothing else has, with the name of this engine.
pub(super) fn mark() -> String {
    let id = Uuid::new_v4();
    let engine = i32::try_from(std::process::id()).ok().and_then(Engine::of);
    engine.map_or_else(
        || id.to_string(),
        |engine| format!("{id} {}", engine.name()),
    )
}

/// Ends what killed engines left. Nobody has to wait for that.
pub fn clear_leftovers() {
    let name = "leftovers".to_string();
    let started = thread::Builder::new().name(name).spawn(|| {
        for _ in 0..LOOKS {
            let left = left();
            if left.is_empty() {
                return;
            }
            tracing::info!("ending {} processes of a killed engine", left.len());
            for one in left {
                one.send(Signal::KILL);
            }
            thread::sleep(PAUSE);
        }
        tracing::warn!("some processes of a killed engine have not ended");
    });
    if let Err(error) = started {
        tracing::warn!("could not look for leftovers: {}", error.kind());
    }
}

/// Everything of this user in a sandbox whose engine has surely ended.
pub(super) fn left() -> Vec<Process> {
    let Some(us) = i32::try_from(std::process::id()).ok().and_then(Engine::of) else {
        return Vec::new();
    };
    let mut all = processes();
    // Their numbers and starts were read first. If another process gets the number of
    // one of them, its start is another one, and it gets no signal.
    all.retain(|one| {
        let engine = engine_of(one.id);
        let life = engine.map(|engine| engine.life(&us));
        if life == Some(Life::Unknown) {
            tracing::info!("left a sandbox alone, since its engine may still run");
        }
        life == Some(Life::Ended)
    });
    all
}

/// The one that has started this process, if it is one of ours.
fn engine_of(id: i32) -> Option<Engine> {
    let folder = format!("/proc/{id}");
    let owner = fs::metadata(&folder).ok()?.uid();
    if owner != geteuid().as_raw() {
        return None;
    }
    let variables = fs::read(format!("{folder}/environ")).ok()?;
    let mut variables = variables.split(|byte| *byte == 0);
    let value = variables.find_map(|one| {
        let value = one.strip_prefix(VARIABLE.as_bytes())?;
        value.strip_prefix(b"=")
    })?;
    let (_, name) = std::str::from_utf8(value).ok()?.split_once(' ')?;
    Engine::named(name)
}

#[derive(Debug, PartialEq, Eq)]
enum Life {
    Runs,
    Ended,
    Unknown,
}

/// Numbers are given again, so an engine is its number with its start. Both mean
/// something else where processes or the time are counted differently.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Engine {
    id: i32,
    start: u64,
    spaces: String,
}

impl Engine {
    fn of(id: i32) -> Option<Self> {
        let start = Process::of(Pid::from_raw(id)?)?.start;
        let space = |name| fs::read_link(format!("/proc/self/ns/{name}"));
        let processes = space("pid").ok()?;
        // Older systems have only one time.
        let time = space("time").unwrap_or_default();
        let spaces = format!("{}{}", processes.display(), time.display());
        Some(Self { id, start, spaces })
    }

    fn name(&self) -> String {
        format!("{} {} {}", self.id, self.start, self.spaces)
    }

    fn named(name: &str) -> Option<Self> {
        let mut words = name.split(' ');
        let engine = Self {
            id: words.next()?.parse().ok()?,
            start: words.next()?.parse().ok()?,
            spaces: words.next()?.into(),
        };
        // Others stand for more than one process.
        (words.next().is_none() && engine.id > 1).then_some(engine)
    }

    fn life(&self, us: &Self) -> Life {
        let Some(id) = Pid::from_raw(self.id).filter(|_| self.spaces == us.spaces) else {
            return Life::Unknown;
        };
        match Process::of(id) {
            Some(now) if now.start == self.start => Life::Runs,
            Some(_) => Life::Ended,
            // Some systems hide processes, and one that ends is there for a while.
            None if test_kill_process(id) == Err(Errno::SRCH) => Life::Ended,
            None => Life::Unknown,
        }
    }
}

#[cfg(test)]
mod tests;
