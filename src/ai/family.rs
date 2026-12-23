//! Finds the processes that a program started, also those that left its group.
//! It reads `/proc`, so without one it finds nothing. That takes a moment, so
//! the search may not be called where others wait.

use std::collections::HashSet;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::os::unix::ffi::OsStringExt;
use std::path::Path;

use rustix::process::{Pid, Signal, kill_process};

/// One process. The time of its start tells it from a later one with its number.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Process {
    id: i32,
    parent: i32,
    start: u64,
}

#[derive(Clone)]
pub(super) struct Family {
    /// `None` if it has ended before anybody could look.
    leader: Option<Process>,
    mark: Vec<u8>,
    known: HashSet<Process>,
}

impl Family {
    /// Children inherit this variable from the program.
    pub const VARIABLE: &str = "CRUISECTL_AI_RUN";

    /// How this variable looks in `/proc`. The name of the folder is random, so
    /// nothing else has it.
    pub fn mark(folder: &Path) -> OsString {
        let start = [Self::VARIABLE, "="].concat();
        [start.as_ref(), folder.as_os_str()].into_iter().collect()
    }

    pub fn new(leader: Pid, folder: &Path) -> Self {
        Self {
            leader: Process::read(leader.as_raw_nonzero().get()),
            mark: Self::mark(folder).into_vec(),
            known: HashSet::new(),
        }
    }

    /// Remembers who belongs to the program now.
    pub fn look(&mut self) {
        let all = processes();
        let known = self.known.iter().chain(&self.leader);
        let known = known.filter(|process| process.is_there());
        let mut ids: HashSet<i32> = known.map(|process| process.id).collect();
        ids.extend(all.iter().map(|one| one.id).filter(|id| self.has_mark(*id)));
        // Each round finds one more generation.
        loop {
            let before = ids.len();
            let children = all.iter().filter(|one| ids.contains(&one.parent));
            let children: Vec<_> = children.map(|one| one.id).collect();
            ids.extend(children);
            if ids.len() == before {
                break;
            }
        }
        let ours = all.into_iter().filter(|one| ids.contains(&one.id));
        self.known = ours.collect();
    }

    fn has_mark(&self, id: i32) -> bool {
        let variables = fs::read(format!("/proc/{id}/environ")).unwrap_or_default();
        let mut variables = variables.split(|byte| *byte == 0);
        variables.any(|variable| variable == self.mark)
    }

    /// Ends all that are known. This process itself is never one of them.
    pub fn kill(&self) {
        for process in self.known.iter().filter(|process| process.is_there()) {
            if let Some(id) = Pid::from_raw(process.id) {
                let _ = kill_process(id, Signal::KILL);
            }
        }
    }

    pub fn is_gone(&self) -> bool {
        !self.known.iter().any(Process::is_there)
    }
}

impl Process {
    /// `None` for one that has ended and only waits to be asked about.
    fn read(id: i32) -> Option<Self> {
        let text = fs::read_to_string(format!("/proc/{id}/stat")).ok()?;
        // The name before it may contain anything.
        let (_, rest) = text.rsplit_once(')')?;
        let mut words = rest.split_whitespace();
        let state = words.next()?;
        let parent = words.next()?.parse().ok()?;
        let start = words.nth(17)?.parse().ok()?;
        (!["Z", "X"].contains(&state)).then_some(Self { id, parent, start })
    }

    fn is_there(&self) -> bool {
        Self::read(self.id).is_some_and(|now| now.start == self.start)
    }
}

fn processes() -> Vec<Process> {
    let Ok(entries) = fs::read_dir("/proc") else {
        return Vec::new();
    };
    let names = entries.filter_map(|entry| Some(entry.ok()?.file_name()));
    let ids = names.filter_map(|name| OsStr::to_str(&name)?.parse().ok());
    ids.filter_map(Process::read).collect()
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use super::*;

    #[test]
    fn a_later_process_with_the_same_number_is_not_the_leader() {
        let mut child = Command::new("sleep").arg("1000").spawn().expect("start");
        let id = i32::try_from(child.id()).ok().and_then(Pid::from_raw);
        let mut family = Family::new(id.expect("an id"), Path::new("/not/there"));
        family.look();
        let found = family.known.len();

        family.leader = family.leader.map(|leader| Process { start: 1, ..leader });
        family.known.clear();
        family.look();

        child.kill().expect("should kill");
        child.wait().expect("should end");
        assert_eq!((found, family.known.len()), (1, 0));
    }
}
