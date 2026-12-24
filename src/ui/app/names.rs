//! What the user calls each session. If two have the same name, both get a number
//! that they keep for as long as they are there.

use std::collections::{BTreeMap, BTreeSet};

use uuid::Uuid;

use crate::domain::{Session, Shell, Snapshot};
use crate::ui::text::plain;

#[derive(Debug)]
struct Named {
    name: String,
    /// No other session with this name has it.
    number: usize,
    is_numbered: bool,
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
        let named = self.named.get(&session)?;
        named.is_numbered.then_some(named.number)
    }

    pub fn with_number(&self, session: Uuid, name: &str) -> String {
        match self.number(session) {
            Some(number) => format!("{name} {number}"),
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

        let there: BTreeSet<Uuid> = all.iter().map(|(id, _)| *id).collect();
        self.named.retain(|id, _| there.contains(id));
        // Those with a number of the last time come first, so that nobody else
        // takes it.
        let (known, new): (Vec<_>, Vec<_>) = all
            .into_iter()
            .partition(|(id, _)| self.kept.contains_key(id));
        for (id, name) in known.into_iter().chain(new) {
            self.add(id, name);
        }
        self.kept.clear();
        self.number_twins();
    }

    fn add(&mut self, id: Uuid, name: String) {
        let is_known = |named: &Named| named.name == name;
        if self.named.get(&id).is_some_and(is_known) {
            return;
        }
        self.named.remove(&id);
        let same = self.named.values().filter(|named| named.name == name);
        let taken: BTreeSet<usize> = same.map(|named| named.number).collect();
        let kept = self.kept.get(&id).copied();
        let kept = kept.filter(|number| *number > 0 && !taken.contains(number));
        let free = (1..=taken.len() + 1).find(|number| !taken.contains(number));
        let named = Named {
            name,
            number: kept.or(free).unwrap_or(1),
            is_numbered: kept.is_some(),
        };
        self.named.insert(id, named);
    }

    fn number_twins(&mut self) {
        let mut counts: BTreeMap<String, usize> = BTreeMap::new();
        for named in self.named.values() {
            *counts.entry(named.name.clone()).or_default() += 1;
        }
        for named in self.named.values_mut() {
            named.is_numbered |= counts[&named.name] > 1;
        }
    }
}
