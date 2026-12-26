//! The deeds that wait for their turn or are on their way, and what was asked
//! about others.

use uuid::Uuid;

use super::known::{Before, Past};
use super::words::{End, UNCLEAR_AT_STOP, not_sent, unchanged, what_followed};
use super::{Order, words};
use crate::domain::{Ask, Deed, DeedId, Errand, ItemRef, MadeItem};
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
            | Deed::ForgetAnswer { pr, .. }
            | Deed::Comment { pr, .. }
            | Deed::Reply { pr, .. }
            | Deed::Resolve { pr, .. }
            | Deed::Review { pr, .. }
            | Deed::SetDraft { pr, .. }
            | Deed::AskReviewers { pr, .. }
            | Deed::AskCopilot { pr, .. }
            | Deed::Describe { pr, .. }
            | Deed::Retitle { pr, .. }
            | Deed::DeleteBranch { pr, .. }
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

/// What the user is asked, and what was known of the same deed then.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Question {
    pub ask: Ask,
    pub past: Past,
    /// Another login with which the same was sent, and nobody knows what became of it.
    pub doubtful_login: Option<String>,
    /// Whether nobody knows what became of another review of the same pull request.
    pub has_doubtful_review: bool,
}

/// The first one of two that belong together.
#[derive(Clone)]
pub struct First {
    /// What the user reads about it.
    pub text: String,
    pub item: Option<MadeItem>,
}

impl First {
    /// With what became of the second one.
    pub fn and(&self, second: &str, is_whole: bool) -> ActionOutcome {
        ActionOutcome::Made {
            text: format!("{} {second}", self.text),
            item: self.item.clone(),
            is_whole,
        }
    }
}

struct Line {
    number: u64,
    /// Changes when the second of two deeds takes the place of the first.
    id: DeedId,
    deed: Deed,
    place: Place,
    /// What the user has agreed to.
    question: Question,
    stage: Stage,
    /// Since it is on disk that the deed is sent.
    before: Option<Before>,
    /// What is made already, if this is the second of two.
    first: Option<First>,
}

/// The question that a client was asked about a deed.
struct Asked {
    by: (Uuid, u64),
    errand: Errand,
    question: Question,
}

/// A client asks about one thing at a time. Some more are for deeds that it has put
/// aside.
const MOST_ASKED: usize = 8;

#[derive(Default)]
pub struct Deeds {
    /// Oldest first.
    asked: Vec<Asked>,
    /// Oldest first.
    lines: Vec<Line>,
}

impl Deeds {
    pub fn forget_client(&mut self, client: Uuid) {
        self.asked.retain(|asked| asked.by.0 != client);
    }

    /// Notes what the client is asked now. It may never answer, so only the last
    /// questions stay.
    pub fn asks(&mut self, order: &Order, question: Question) {
        let by = order.by;
        self.asked.retain(|asked| asked.by != by);
        self.asked.push(Asked {
            by,
            errand: order.errand.clone(),
            question,
        });
        let is_its = |asked: &Asked| asked.by.0 == by.0;
        if self.asked.iter().filter(|asked| is_its(asked)).count() > MOST_ASKED
            && let Some(first) = self.asked.iter().position(is_its)
        {
            self.asked.remove(first);
        }
    }

    /// Whether this was the very question that the client answers now. An answer
    /// counts only once.
    pub fn was_asked(&mut self, order: &Order, question: &Question) -> bool {
        let at = self.asked.iter().position(|asked| asked.by == order.by);
        let asked = at.map(|at| self.asked.remove(at));
        asked.is_some_and(|asked| asked.errand == order.errand && asked.question == *question)
    }

    /// Whether the client was asked just this, knowing the same of the deed.
    pub fn knows(&self, order: &Order, past: Past) -> Option<&Ask> {
        let mut asked = self.asked.iter();
        let asked = asked.find(|asked| asked.by == order.by && asked.errand == order.errand)?;
        (asked.question.past == past).then_some(&asked.question.ask)
    }

    pub fn add(&mut self, number: u64, order: &Order, question: Question) {
        let deed = order.errand.deed.clone();
        self.lines.push(Line {
            number,
            id: order.id(),
            place: Place::of(&deed),
            deed,
            question,
            stage: Stage::Waits,
            before: None,
            first: None,
        });
    }

    /// Whether this very deed waits or is on its way.
    pub fn has(&self, id: &DeedId) -> bool {
        let mut lines = self.lines.iter();
        lines.any(|line| line.id == *id && line.stage != Stage::Over)
    }

    /// Whether a review of the same pull request waits or is on its way.
    pub fn has_review_like(&self, deed: &Deed) -> bool {
        let is_review = |deed: &Deed| matches!(deed, Deed::Review { .. });
        let place = Place::of(deed);
        let mut lines = self.lines.iter().filter(|line| line.stage != Stage::Over);
        is_review(deed) && lines.any(|line| is_review(&line.deed) && line.place == place)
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
    pub fn is_agreed(&self, number: u64, question: &Question) -> bool {
        let mut lines = self.lines.iter();
        lines.any(|line| line.number == number && line.question == *question)
    }

    /// It is about to be sent, and this was known before.
    pub fn begins(&mut self, number: u64, before: Before) {
        if let Some(line) = self.line(number) {
            line.before = Some(before);
        }
    }

    /// What was known before, for the one who notes how it ended.
    pub fn take_before(&mut self, number: u64) -> Option<Before> {
        self.line(number)?.before.take()
    }

    /// The first of two is made, so the second takes its place.
    pub fn goes_on(&mut self, number: u64, next: &Order, first: First) {
        if let Some(line) = self.line(number) {
            line.id = next.id();
            line.deed = next.errand.deed.clone();
            line.stage = Stage::Waits;
            line.first = Some(first);
        }
    }

    fn line(&mut self, number: u64) -> Option<&mut Line> {
        self.lines.iter_mut().find(|line| line.number == number)
    }

    pub fn send_off(&mut self, number: u64) {
        self.set(number, Stage::Sent);
    }

    pub fn is_over(&mut self, number: u64) {
        self.set(number, Stage::Over);
    }

    fn set(&mut self, number: u64, stage: Stage) {
        if let Some(line) = self.line(number) {
            line.stage = stage;
        }
    }

    /// Removes all that got this far.
    fn take(&mut self, stage: Stage) -> Vec<Line> {
        let taken = self.lines.extract_if(.., |line| line.stage == stage);
        taken.collect()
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
    /// Drops the deeds that were not sent yet. Returns how each one ended.
    pub fn drop_waiting_deeds(&mut self) -> Vec<(u64, ActionOutcome)> {
        let dropped = self.deeds.take(Stage::Waits);
        let end = |line: Line| {
            self.log_end_of_begun(line.number, STOPPING);
            if let Some(before) = line.before {
                self.undo_deed(&line.id, before);
            }
            let outcome = match line.first {
                Some(first) => first.and(&not_sent(&words::label(&line.deed), STOPPING), false),
                None => ActionOutcome::Failed(unchanged(STOPPING)),
            };
            (line.number, outcome)
        };
        dropped.into_iter().map(end).collect()
    }

    /// The engine ends now, so nobody will hear what became of the deeds that are
    /// on their way. Returns how each one ended.
    pub fn end_deeds(&mut self) -> Vec<(u64, ActionOutcome)> {
        let mut ended = self.drop_waiting_deeds();
        let sent = self.deeds.take(Stage::Sent);
        let end = |line: Line| {
            self.log_end_of_begun(line.number, UNCLEAR_AT_STOP);
            if let Some(before) = line.before {
                self.end_deed(&line.id, before, &End::Unclear);
            }
            let outcome = match line.first {
                Some(first) => {
                    let label = words::label(&line.deed);
                    first.and(&what_followed(&End::Unclear, &label), false)
                }
                None => ActionOutcome::Failed(UNCLEAR_AT_STOP.into()),
            };
            (line.number, outcome)
        };
        ended.extend(sent.into_iter().map(end));
        ended
    }
}
