//! The deeds that wait for their turn or are on their way, and what was asked
//! about others.

use std::collections::HashMap;

use uuid::Uuid;

use super::words::{UNCLEAR_AT_STOP, unchanged};
use crate::domain::{Ask, Deed, ItemRef};
use crate::engine::state::State;
use crate::engine::text::STOPPING;
use crate::ports::{GitHubItem, RunId};
use crate::protocol::ActionOutcome;

/// What a deed changes. Two deeds at the same place go one after another.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Place {
    Item(GitHubItem),
    Branch { repo: String, branch: String },
}

impl Place {
    fn of(deed: &Deed) -> Self {
        match deed {
            Deed::Link { pr, .. }
            | Deed::ForgetLink { pr }
            | Deed::Answer { pr, .. }
            | Deed::Comment { pr, .. }
            | Deed::Reply { pr, .. }
            | Deed::Resolve { pr, .. }
            | Deed::Review { pr, .. }
            | Deed::SetDraft { pr, .. }
            | Deed::AskReviewers { pr, .. }
            | Deed::AskCopilot { pr, .. }
            | Deed::Describe { pr, .. }
            | Deed::Merge { pr, .. } => Self::Item(GitHubItem::Pr(pr.clone())),
            Deed::Rerun { repo, run, .. }
            | Deed::Cancel { repo, run, .. }
            | Deed::Deploy { repo, run, .. } => Self::Item(run_item(repo, *run)),
            Deed::Open { repo, branch, .. } | Deed::Start { repo, branch, .. } => Self::Branch {
                repo: repo.clone(),
                branch: branch.clone(),
            },
        }
    }
}

pub fn run_item(repo: &str, id: u64) -> GitHubItem {
    let repo = repo.into();
    GitHubItem::Run(RunId { repo, id })
}

/// What is known of this deed on GitHub before it is made.
pub fn item(deed: &Deed) -> Option<GitHubItem> {
    match Place::of(deed) {
        Place::Item(item) => Some(item),
        Place::Branch { .. } => None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    /// Surely not sent yet.
    Waits,
    Sent,
    /// It is over, but what it changed wasn't read yet.
    Over,
}

struct Line {
    number: u64,
    place: Place,
    /// What the user has agreed to.
    ask: Ask,
    stage: Stage,
}

/// The question that a client was asked about a deed.
struct Asked {
    deed: Deed,
    ask: Ask,
}

#[derive(Default)]
pub struct Deeds {
    /// By client and request.
    asked: HashMap<(Uuid, u64), Asked>,
    /// Oldest first.
    lines: Vec<Line>,
}

impl Deeds {
    pub fn forget_client(&mut self, client: Uuid) {
        self.asked.retain(|(known, _), _| *known != client);
    }

    /// Notes what the client is asked now.
    pub fn asks(&mut self, by: (Uuid, u64), deed: Deed, ask: Ask) {
        self.asked.insert(by, Asked { deed, ask });
    }

    /// Whether this was the very question that the client answers now. An answer
    /// counts only once.
    pub fn was_asked(&mut self, by: (Uuid, u64), deed: &Deed, ask: &Ask) -> bool {
        let asked = self.asked.remove(&by);
        asked.is_some_and(|asked| asked.deed == *deed && asked.ask == *ask)
    }

    pub fn add(&mut self, number: u64, deed: &Deed, ask: Ask) {
        self.lines.push(Line {
            number,
            place: Place::of(deed),
            ask,
            stage: Stage::Waits,
        });
    }

    pub fn remove(&mut self, number: u64) {
        self.lines.retain(|line| line.number != number);
    }

    /// Whether nothing at the same place is before it. `None` if it is dropped.
    pub fn is_next(&self, number: u64) -> Option<bool> {
        let at = self.lines.iter().position(|line| line.number == number)?;
        let place = &self.lines[at].place;
        let mut before = self.lines[..at].iter();
        Some(!before.any(|line| line.place == *place))
    }

    /// Whether the user has agreed to just this.
    pub fn is_agreed(&self, number: u64, ask: &Ask) -> bool {
        let mut lines = self.lines.iter();
        lines.any(|line| line.number == number && line.ask == *ask)
    }

    pub fn send_off(&mut self, number: u64) {
        self.set(number, Stage::Sent);
    }

    pub fn is_over(&mut self, number: u64) {
        self.set(number, Stage::Over);
    }

    fn set(&mut self, number: u64, stage: Stage) {
        for line in self.lines.iter_mut().filter(|line| line.number == number) {
            line.stage = stage;
        }
    }

    /// Removes all that got this far, and returns their numbers.
    fn take(&mut self, stage: Stage) -> Vec<u64> {
        let taken = self.lines.extract_if(.., |line| line.stage == stage);
        taken.map(|line| line.number).collect()
    }

    /// What is being changed, each once.
    pub fn under_way(&self) -> Vec<ItemRef> {
        let mut items = Vec::new();
        for line in &self.lines {
            let item = match &line.place {
                Place::Item(GitHubItem::Pr(pr)) => ItemRef::Pr(pr.clone()),
                Place::Item(GitHubItem::Run(run)) => ItemRef::Run(run.id),
                Place::Branch { .. } => continue,
            };
            if !items.contains(&item) {
                items.push(item);
            }
        }
        items
    }
}

impl State {
    /// Drops the deeds that were not sent yet. Returns their numbers.
    pub fn drop_waiting_deeds(&mut self) -> Vec<u64> {
        let dropped = self.deeds.take(Stage::Waits);
        for number in &dropped {
            self.log_end_of_begun(*number, STOPPING);
        }
        dropped
    }

    /// The engine ends now, so nobody will hear what became of the deeds that are
    /// on their way. Returns how each one ended.
    pub fn end_deeds(&mut self) -> Vec<(u64, ActionOutcome)> {
        let dropped = self.drop_waiting_deeds().into_iter();
        let dropped = dropped.map(|number| (number, ActionOutcome::Failed(unchanged(STOPPING))));
        let mut ended: Vec<_> = dropped.collect();
        let sent = self.deeds.take(Stage::Sent);
        let end = |number| {
            self.log_end_of_begun(number, UNCLEAR_AT_STOP);
            (number, ActionOutcome::Failed(UNCLEAR_AT_STOP.into()))
        };
        ended.extend(sent.into_iter().map(end));
        ended
    }
}
