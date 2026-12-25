//! What the user calls each session. If two have the same name, both get a number
//! that they keep for as long as they are there.

use std::collections::{BTreeMap, BTreeSet};

use uuid::Uuid;

use crate::domain::{Session, Shell, Snapshot};
use crate::ui::text::plain;

#[derive(Debug)]
struct Named {
    name: String,
    /// Only if the name alone isn't enough.
    number: Option<usize>,
}

impl Named {
    /// With the number. No two sessions have the same.
    fn whole(&self) -> String {
        match self.number {
            Some(number) => numbered(&self.name, number),
            None => self.name.clone(),
        }
    }
}

fn numbered(name: &str, number: usize) -> String {
    format!("{name} {number}")
}

#[derive(Debug, Default)]
pub(super) struct Names {
    named: BTreeMap<Uuid, Named>,
    /// The numbers of the last time, for sessions that haven't been seen yet.
    kept: BTreeMap<Uuid, usize>,
}

pub(super) fn of_agent(agent: &Session, snapshot: &Snapshot) -> String {
    plain(&format!("{} on {}", agent.agent, snapshot.story_of(agent)))
}

pub(super) fn of_shell(shell: &Shell) -> String {
    plain(&shell.name())
}

impl Names {
    /// The numbers from the last time.
    pub fn with(kept: BTreeMap<Uuid, usize>) -> Self {
        Self {
            named: BTreeMap::new(),
            kept,
        }
    }

    /// The number, if the name alone isn't enough.
    pub fn number(&self, session: Uuid) -> Option<usize> {
        self.named.get(&session)?.number
    }

    pub fn with_number(&self, session: Uuid, name: &str) -> String {
        match self.number(session) {
            Some(number) => numbered(name, number),
            None => name.into(),
        }
    }

    /// All the numbers that can be seen.
    pub fn numbers(&self) -> BTreeMap<Uuid, usize> {
        let all = self.named.keys();
        all.filter_map(|id| Some((*id, self.number(*id)?)))
            .collect()
    }

    /// With each snapshot, the oldest sessions first.
    pub fn follow(&mut self, snapshot: &Snapshot) {
        let agents = snapshot.sessions.iter();
        let agents = agents.map(|agent| (agent.id, of_agent(agent, snapshot)));
        let shells = snapshot.shells.iter();
        let shells = shells.map(|shell| (shell.id, of_shell(shell)));
        let all: Vec<(Uuid, String)> = agents.chain(shells).collect();

        let mut known = std::mem::take(&mut self.named);
        for (id, name) in &all {
            let same = known.remove(id).filter(|named| named.name == *name);
            let new = || Named {
                name: name.clone(),
                number: None,
            };
            self.named.insert(*id, same.unwrap_or_else(new));
        }
        let mut taken = self.taken();
        self.take_kept(&all, &mut taken);
        self.number_new(&all, &mut taken);
    }

    /// The whole names of those with a number.
    fn taken(&self) -> BTreeSet<String> {
        let all = self.named.values();
        let numbered = all.filter(|named| named.number.is_some());
        numbered.map(Named::whole).collect()
    }

    /// Those with a number of the last time come first, so that nobody else takes
    /// it.
    fn take_kept(&mut self, all: &[(Uuid, String)], taken: &mut BTreeSet<String>) {
        let kept = std::mem::take(&mut self.kept);
        for (id, name) in all {
            let number = kept.get(id).copied().filter(|number| *number > 0);
            let free = number.filter(|number| taken.insert(numbered(name, *number)));
            if let Some(named) = self.named.get_mut(id).filter(|_| free.is_some()) {
                named.number = free;
            }
        }
    }

    /// Gives a number to those that could be mixed up with another one. It must
    /// not make the name of a third one, such as of a folder called "api 1".
    fn number_new(&mut self, all: &[(Uuid, String)], taken: &mut BTreeSet<String>) {
        let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
        for (_, name) in all {
            *counts.entry(name).or_default() += 1;
        }
        let most = 2 * all.len() + 1;
        for (id, name) in all {
            let is_clear = counts[name.as_str()] == 1 && !taken.contains(name);
            let Some(named) = self.named.get_mut(id) else {
                continue;
            };
            if is_clear || named.number.is_some() {
                continue;
            }
            let is_free = |number: &usize| {
                let whole = numbered(name, *number);
                !counts.contains_key(whole.as_str()) && !taken.contains(&whole)
            };
            named.number = (1..=most).find(is_free);
            taken.insert(named.whole());
        }
    }
}

#[cfg(test)]
mod tests;
