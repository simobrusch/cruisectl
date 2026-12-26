//! What is saved about a work.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{
    Conversation, Files, Fingerprint, Hold, LimitKind, LoopRules, MERGES, Open, OrderId, RED_TESTS,
    RERUNS, REVIEWS, Rejection, Spent, Step, StepRecord, TRIES, Tree, Waited, Waiting, Why, WorkId,
};
use crate::domain::{PrId, Sha, StoryKey};

/// A work and how far it is. [`Work::read`] reads what any version has saved,
/// so a new field needs a default there.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Work {
    pub id: WorkId,
    pub story: StoryKey,
    pub repo: String,
    pub branch: String,
    pub phase: Phase,
    /// How many fixes by an agent there were after a push.
    pub round: u8,
    pub hold: Option<Hold>,
    /// The step that has begun and hasn't ended, as far as we know.
    pub step: Option<StepRecord>,
    /// The conversation of the agent that writes. A reviewer never gets it.
    pub conversation: Option<Conversation>,
    /// The commit that the branch started from. The work folder exists once
    /// this is known.
    pub base: Option<Sha>,
    /// The newest commit in the work folder.
    pub head: Option<Sha>,
    /// The newest commit on GitHub.
    pub pushed: Option<Sha>,
    /// The commit that our own reviewer has read last.
    pub reviewed: Option<Sha>,
    pub pr: Option<PrId>,
    /// Whether the pull request was marked as ready for review when we looked
    /// last.
    pub is_ready: bool,
    /// The user knows that it is ready and still wants the rest to be finished.
    pub is_finishing: bool,
    /// What is left to do, as far as we know.
    pub open: Vec<Open>,
    /// Orders that an agent has carried out in the folder. GitHub doesn't have
    /// them yet.
    pub carried_out: Vec<Open>,
    /// Open orders for which an agent has changed files without coming to its
    /// end.
    pub begun: Vec<OrderId>,
    /// The number of the next order.
    pub next_order: OrderId,
    /// Comments that the agent rejected. They aren't open any more.
    pub rejected: Vec<Rejection>,
    /// The rounds before, to notice a standstill.
    pub past: Vec<RoundMark>,
    pub reruns: Vec<Reruns>,
    /// The runs that refused the title before we changed it. They say nothing about the
    /// new one.
    pub refused: Vec<Attempt>,
    pub spent: Spent,
    /// Since when the phase or the hold is as it is.
    pub since: Timestamp,
    pub files: Files,
    /// The commit that the text of the pull request calls clean.
    pub described: Option<Sha>,
    /// What it waits for, if that passes without the user.
    pub wait: Option<Waiting>,
    /// How long it has waited for this commit, once per kind of wait.
    pub waited: Vec<Waited>,
    pub counts: Counts,
    /// A part that tells what is only here could not be read once. This stays, since
    /// nobody can tell any more what it was.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub has_lost: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Phase {
    Queued,
    /// In this step, or about to begin it.
    Doing(Step),
    /// It is pushed, and GitHub has to say what it thinks of it.
    Checking,
    /// The user can send it to the team.
    Clean,
    WithTeam,
    Merged,
    Dropped,
}

impl Phase {
    /// Whether nothing comes after it.
    pub fn is_over(self) -> bool {
        matches!(self, Self::Merged | Self::Dropped)
    }
}

/// What a round started with.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoundMark {
    pub tree: Tree,
    #[serde(default)]
    pub failures: Vec<Fingerprint>,
    /// Whether an agent tried to fix them since.
    #[serde(default = "yes")]
    pub has_fix: bool,
}

/// How often we started a workflow run again.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reruns {
    pub run: u64,
    #[serde(default = "all_reruns")]
    pub times: u8,
    /// The attempt that we replaced last. As long as GitHub still shows it, the
    /// new one is on its way.
    #[serde(default)]
    pub attempt: u32,
}

/// One attempt of a workflow run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attempt {
    pub run: u64,
    pub attempt: u32,
}

fn yes() -> bool {
    true
}

fn all_reruns() -> u8 {
    RERUNS
}

/// A count that a saved work lacks counts as used up, so the user is asked the
/// next time that it matters.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default = "Counts::used_up")]
pub struct Counts {
    /// Steps begun so far, for their IDs.
    pub steps: u32,
    /// Tries of the present step that failed.
    pub failed: u8,
    /// Failed runs of our own tests in a row.
    pub red: u8,
    /// Whether the last run of our own tests failed, whatever the user has said since.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub is_red: bool,
    /// Merges of the main branch since the user had a say.
    pub merges: u8,
    /// Reviews since the user had a say.
    pub reviews: u8,
    /// Whether the main branch was merged and the tests weren't green since.
    pub is_merged: bool,
    /// Whether we have tried to repair the title of the pull request. There is one try for
    /// each work. Versions that didn't save this have never tried.
    #[serde(default)]
    pub is_retitled: bool,
    /// How often the user allowed the time and the price of a work once more.
    pub more: u32,
}

impl Counts {
    /// What is safe if nobody knows better.
    pub(super) fn used_up() -> Self {
        Self {
            steps: 0,
            failed: TRIES,
            red: RED_TESTS,
            // Tests that pass would push what an agent may have built only by half.
            is_red: false,
            merges: MERGES,
            reviews: REVIEWS,
            is_merged: true,
            is_retitled: true,
            more: 0,
        }
    }
}

impl Work {
    /// A work that waits in the queue.
    pub fn new(id: WorkId, story: StoryKey, repo: String, branch: String, now: Timestamp) -> Self {
        Self {
            id,
            story,
            repo,
            branch,
            phase: Phase::Queued,
            round: 0,
            hold: None,
            step: None,
            conversation: None,
            base: None,
            head: None,
            pushed: None,
            reviewed: None,
            pr: None,
            is_ready: false,
            is_finishing: false,
            open: Vec::new(),
            carried_out: Vec::new(),
            begun: Vec::new(),
            next_order: OrderId(1),
            rejected: Vec::new(),
            past: Vec::new(),
            reruns: Vec::new(),
            refused: Vec::new(),
            spent: Spent::default(),
            since: now,
            files: Files::default(),
            described: None,
            wait: None,
            waited: Vec::new(),
            counts: Counts::default(),
            has_lost: false,
        }
    }

    /// The commit that is only here, if there is one.
    pub fn unpushed(&self) -> Option<&Sha> {
        self.head.as_ref().filter(|_| self.head != self.pushed)
    }

    /// Whether the user is asked about a step that only goes on with the right login at GitHub,
    /// so that another one can help, and whether it is still the question that they saw at `seen`.
    pub fn may_change_login(&self, seen: Timestamp) -> bool {
        let asks = self.hold.as_ref().is_some_and(Hold::takes_other_login);
        asks && self.since == seen
    }

    /// Whether it is known which story and which branch it is about.
    pub(super) fn has_place(&self) -> bool {
        ![&self.story.0, &self.repo, &self.branch].contains(&&String::new())
    }

    /// Whether an agent runs for it or may still run, also while the user is
    /// asked or while it is being stopped.
    pub fn runs_agent(&self) -> bool {
        let may_run = |record: &StepRecord| record.step.needs_agent() && !record.is_gone;
        self.step.as_ref().is_some_and(may_run)
    }

    /// Whether it could go on at once if it had an agent.
    pub fn waits_for_agent(&self) -> bool {
        self.is_under_way() && self.wait.is_some_and(|wait| wait.why == Why::Slot)
    }

    /// Whether it is in a step or between two, without waiting for the user.
    pub(super) fn is_under_way(&self) -> bool {
        matches!(self.phase, Phase::Doing(_)) && self.hold.is_none()
    }

    /// The limit that all steps together have reached.
    pub(super) fn limit_reached(&self, rules: &LoopRules) -> Option<LimitKind> {
        let times = u64::from(self.counts.more).saturating_add(1);
        let is_used = |used: u64, limit: u64| used >= limit.saturating_mul(times);
        let price = self.spent.micro_dollars.unwrap_or(0);
        if is_used(self.spent.seconds, rules.seconds) {
            Some(LimitKind::Time)
        } else if is_used(price, rules.micro_dollars) {
            Some(LimitKind::Price)
        } else {
            None
        }
    }

    /// What all steps together may still cost.
    pub fn micro_dollars_left(&self, rules: &LoopRules) -> u64 {
        self.left(rules.micro_dollars, self.spent.micro_dollars.unwrap_or(0))
    }

    /// How long all steps together may still take.
    pub fn seconds_left(&self, rules: &LoopRules) -> u64 {
        self.left(rules.seconds, self.spent.seconds)
    }

    fn left(&self, limit: u64, used: u64) -> u64 {
        let times = u64::from(self.counts.more).saturating_add(1);
        limit.saturating_mul(times).saturating_sub(used)
    }

    /// An ID that this work has never had. The time keeps it apart even if the
    /// count was lost, the count if the clock was set back.
    pub(super) fn next_id(&self, now: Timestamp) -> Uuid {
        // 62 bits of a random UUID are free here; the others name its version.
        const TIME: u64 = (1 << 45) - 1;
        let time = now.as_millisecond().cast_unsigned() & TIME;
        let count = u64::from(self.counts.steps) & 0xffff;
        Uuid::from_u128(self.id.0.as_u128() ^ u128::from(time << 16 | count))
    }
}
