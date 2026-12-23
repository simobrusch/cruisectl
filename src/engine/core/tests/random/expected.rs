//! The calls that a change, or its exact reverse, may send to Jira. This is
//! worked out here from the lists before the change, not by the engine.

use super::super::fake::name_of;
use super::super::ranked;
use super::claim::{Claim, find, is_in, sprint_of, statuses_with};
use crate::domain::{Action, Story};
use crate::engine::board::Step;

/// A change that the engine accepted, and the board before it.
#[derive(Clone)]
pub struct Change {
    pub action: Action,
    pub before: Vec<Story>,
}

/// What an undo may send, and what must be true once it is done.
#[derive(Default)]
pub struct Reverse {
    pub calls: Vec<String>,
    pub claims: Vec<Claim>,
}

pub fn names(action: &Action) -> Vec<String> {
    match action {
        Action::MoveStory { key, .. } | Action::Rank { key, .. } => vec![key.0.clone()],
        Action::SetSprint { keys, .. } => keys.iter().map(|key| key.0.clone()).collect(),
        Action::Undo { .. } | Action::SkipUndo => Vec::new(),
    }
}

/// The calls for the action itself, as the fake notes them.
pub fn calls(action: &Action, stories: &[Story]) -> Vec<String> {
    match action {
        Action::MoveStory { key, to, .. } => {
            let from = &find(stories, &key.0).status.name;
            vec![format!("move {key}: {from} > {}", name_of(to))]
        }
        Action::Rank { key, before } => {
            let before = before.as_ref().map(|before| before.0.as_str());
            vec![rank_call(&key.0, before)]
        }
        Action::SetSprint { sprint, .. } => vec![sprint_call(&names(action), *sprint)],
        Action::Undo { .. } | Action::SkipUndo => Vec::new(),
    }
}

/// The call for one step of the engine.
pub fn call(step: &Step) -> String {
    match step {
        Step::Move { key, from, to, .. } => {
            let to = name_of(&to.statuses[0]);
            format!("move {key}: {} > {to}", from.name)
        }
        Step::Rank { key, before, .. } => {
            rank_call(&key.0, before.as_ref().map(|key| key.0.as_str()))
        }
        Step::Sprint { keys, sprint, .. } => {
            let names: Vec<String> = keys.iter().map(|key| key.0.clone()).collect();
            sprint_call(&names, *sprint)
        }
    }
}

fn rank_call(name: &str, before: Option<&str>) -> String {
    format!("rank {name}: {}", before.unwrap_or("the end"))
}

fn sprint_call(names: &[String], sprint: Option<u64>) -> String {
    format!("sprint {}: {sprint:?}", names.join(" "))
}

impl Change {
    /// `moved` are the stories that the change really moved, `now` is the
    /// board when the user asks for the undo.
    pub fn reverse(&self, moved: &[String], now: &[Story]) -> Reverse {
        match &self.action {
            Action::MoveStory { key, to, .. } => {
                let old = &find(&self.before, &key.0).status.name;
                // Jira may have picked any status of the column.
                let picked = statuses_with(name_of(to));
                let call = |picked| format!("move {key}: {picked} > {old}");
                Reverse {
                    calls: picked.iter().map(call).collect(),
                    claims: vec![Claim::Status(key.0.clone(), vec![old.clone()])],
                }
            }
            Action::Rank { key, .. } => {
                let next = self.next(&key.0, &[], now);
                Reverse {
                    calls: vec![rank_call(&key.0, next.as_deref())],
                    claims: Claim::rank(&key.0, next.as_deref(), now)
                        .into_iter()
                        .collect(),
                }
            }
            Action::SetSprint { .. } => self.reverse_sprint(moved, now),
            Action::Undo { .. } | Action::SkipUndo => Reverse::default(),
        }
    }

    fn reverse_sprint(&self, moved: &[String], now: &[Story]) -> Reverse {
        let mut reverse = Reverse::default();
        for list in super::LISTS {
            let mut back = ranked(self.before.clone(), list);
            back.retain(|name| moved.contains(name));
            if back.is_empty() {
                continue;
            }
            reverse.calls.push(sprint_call(&back, list));
            for name in &back {
                let next = self.next(name, &back, now);
                reverse.claims.push(Claim::Sprint(name.clone(), list));
                // Without a follower, the end of the list is right already.
                if let Some(next) = next {
                    reverse.calls.push(rank_call(name, Some(&next)));
                    reverse.claims.push(Claim::Order(name.clone(), next));
                }
            }
        }
        reverse
    }

    /// The first story behind this one before the change that is still in the
    /// list, or comes back into it together with this one.
    fn next(&self, name: &str, back: &[String], now: &[Story]) -> Option<String> {
        let list = sprint_of(&self.before, name);
        let order = ranked(self.before.clone(), list);
        let mut behind = order.into_iter().skip_while(|other| other != name).skip(1);
        behind.find(|other| back.contains(other) || is_in(now, other, list))
    }
}
