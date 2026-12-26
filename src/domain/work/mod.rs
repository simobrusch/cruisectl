//! The automatic loop: the way from a story to a clean draft pull request.
//!
//! Nothing here does anything, and nothing reads a clock. [`next`] takes a
//! [`Work`] and an [`Event`] and gives the new work and the next [`Order`]. The
//! engine saves the work, then carries out the order, and tells what came of it.
//! After a crash [`after_restart`] looks before anything is repeated.
//!
//! What an agent says is only shown. It can end in a question to the user, but
//! nothing goes on because of it. The one exception: it can reject a comment of
//! an AI with a reason, which the user sees.
//!
//! # What the engine promises
//!
//! - It saves the work before it carries out the order, and handles the events
//!   of a work one after another.
//! - Every order gets an answer: `Do` and `Stop` an `Ended`, `LookUp` a `Found`,
//!   `ReadFacts` the `Facts`. If it can't tell, it says so with `Unclear` or with
//!   a gap in the evidence, and doesn't stay silent.
//! - `NotDone` means that nothing of the step runs any more. If a program may
//!   still run in the folder, the answer is `Unclear`.
//! - If an agent can't begin because GitHub gives no answer, it ends with
//!   `Unreachable`, and nothing of it has run.
//! - After a step that was stopped, it gives `Ended` with `Stopped`, not with
//!   `Failed`.
//! - Only a step or a user who has taken over changes the folder. The user gets
//!   it only when no step runs there any more.
//! - `HandBack` comes only when the folder is quiet: the user's session has
//!   ended and no merge or rebase is half done. It has the files as they are
//!   then.
//! - `Files`, `Tested` and `MergedMain` have the files as they are when the
//!   program has ended. Any other end says nothing about them, so the work
//!   orders `ReadFolder` before the next step. Its answer is `Read`.
//! - Before [`after_restart`], no program of the engine before runs any more.
//!   Where that isn't certain, the answer to `LookUp` is `Unclear`.
//! - The agent hears of the points in `before.told`, and its answers name them
//!   as they are there.
//! - `Spent` is what this step alone used up. If a program counts a resumed
//!   conversation as a whole, it is the difference. `turns` is above 0 only if
//!   the conversation exists and can be resumed.
//! - A conversation with `is_started` is resumed. Any other is begun with the ID
//!   from the record.
//! - The reason of a rejected remark becomes its answer in the evidence. The
//!   finding of a later review that says the same has the same ID.
//! - While a work waits for GitHub, `Facts` come at least every
//!   [`FACTS_EVERY`]. Three times as long still counts as waiting; a longer gap
//!   means that nobody could look.
//! - `Spent` without a price means that it is unknown. The work then says so in
//!   `is_price_complete`, and its price is "at least".
//! - A [`Tree`] is made in the same way each time, from all files that a commit
//!   would take. So the tested files have the ID of the commit made from them.
//!   If a new version makes it in another way, every folder looks changed.
//! - `Plan` and `Review` only read.
//! - A review reads `before.head`, which is the pushed commit.
//! - The facts are from after the last push, and `findings` is `None` until our
//!   review of exactly that commit has been read.

mod accidents;
mod ended;
mod event;
mod files;
mod finishing;
mod hold;
mod judge;
mod learn;
mod next;
mod order_text;
mod page;
mod points;
mod progress;
mod queue;
mod recover;
mod rules;
mod saved;
mod settle;
mod state;
mod step;
#[cfg(test)]
mod tests;
mod text;
mod turn;
mod user;
mod view;
mod waiting;
mod whole;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::StoryKey;
pub use super::weakened::WeakId;

pub use event::{Event, Facts, FirstError, Found, Next, Order, Wish};
pub use files::{Files, Folder};
pub use hold::{
    Answer, Change, FindingId, Hold, LeftOver, Need, Open, OrderId, Rejection, Settled, Standstill,
    Waited, Waiting, Why,
};
pub use judge::{Verdict, judge};
pub use next::next;
pub use order_text::{
    FixAnswers, FixOrder, NoAnswers, NotTold, PointFacts, answers_shape, fix_order, needs_code,
    read_answers, settle_findings,
};
pub use page::{HowEnded, PastEnd, PastStep, SeenPlan, SeenTests, TestsEnd, WorkPage};
pub use progress::Fingerprint;
pub use queue::may_start;
pub use recover::{after_restart, inspect_anew};
pub use rules::{
    FACTS_EVERY, LoopLimits, LoopRules, MERGES, RED_TESTS, RERUNS, REVIEWS, ROUNDS, TRIES,
};
pub use settle::{AskedChange, AskedPoint, Dispute, ToSettle, Unsettled};
pub use state::{Counts, Phase, Reruns, RoundMark, Work};
pub use step::{
    Before, Conversation, LimitKind, Merged, Spent, Step, StepEnd, StepRecord, Tree, Yield,
};

pub use view::{HandOver, RunNotes, UserWish, WorkRequest, WorkView};

/// One story in one repo.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct WorkId(pub Uuid);

/// What says which work it is. The database keeps these beside the work, so
/// they are known even if the rest can't be read.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkPlace {
    pub id: WorkId,
    pub story: StoryKey,
    pub repo: String,
    pub branch: String,
}

/// How far the pull request is on GitHub.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PrState {
    Draft,
    /// Somebody marked it as ready for review, so people may read it now.
    Ready,
    Merged,
    Closed,
}
