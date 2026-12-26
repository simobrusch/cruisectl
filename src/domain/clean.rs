//! Whether a pull request is clean, not clean, or whether nobody can know.
//!
//! An automatic loop relies on "clean", so every doubt has to become a [`Gap`].

use serde::{Deserialize, Serialize};

use super::checks::{Outcome, Presence, Weighed, has_read_all, in_order, weigh};
use super::{Check, CheckState, Need, Required, Sha};
use crate::clean::clean;

pub use answers::{OwnAnswer, settles};
pub use later::ResolvedThread;
pub use repeats::Repeat;
pub(super) use runs::maybe_replaced;
use runs::runs_to_explain;

/// What is known about the newest commit of a pull request. Every fact has to be
/// from `head`; what belongs to an older commit must not be here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Evidence {
    pub head: Sha,
    /// The checks of `head`; older attempts may be among them.
    pub checks: Vec<Check>,
    /// The workflow runs of `head` at their newest attempt, each as a check with
    /// the name of its workflow. They tell of jobs that don't exist yet. `None`
    /// if they are unknown.
    pub runs: Option<Vec<Check>>,
    pub required: Vec<Required>,
    pub ai_remarks: Vec<AiRemark>,
    /// `None` while GitHub is still working it out.
    pub conflict: Option<bool>,
    /// The changed files below `.github/`, and only those. Any other path here
    /// counts just the same.
    pub changed_checks: Vec<String>,
    /// What could not be read.
    pub gaps: Vec<Gap>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct RemarkId(pub String);

/// One comment of an AI. An answer counts for this comment only, so a later one
/// in the same thread opens the thread again. That the code around it has
/// changed is no answer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AiRemark {
    pub id: RemarkId,
    pub kind: RemarkKind,
    pub answer: Option<Answered>,
}

/// In doubt it is a `Thread`, for example a comment in the conversation that may
/// name something to fix.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RemarkKind {
    /// It is about lines of the change, or may be.
    Thread,
    /// The text of a review that asks for changes.
    ChangesRequested,
    /// An overview with nothing to fix.
    Summary,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Answered {
    /// Somebody resolved the thread on GitHub.
    Resolved,
    Fixed {
        commit: Sha,
        /// Whether the branch has the commit. `None` if that is unknown.
        in_branch: Option<bool>,
    },
    /// The reason, without which it doesn't count.
    Rejected(String),
    /// Somebody read it. That is enough for a summary only.
    Seen,
}

/// Neither the flaws nor the gaps of `Unknown` are ever empty. The most important
/// reason is first.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Cleanliness {
    /// The commit that is clean. Compare it with the head again before you rely
    /// on it: somebody may have pushed since.
    Clean(Sha),
    NotClean {
        flaws: Vec<Flaw>,
        gaps: Vec<Gap>,
    },
    Unknown(Vec<Gap>),
}

impl Cleanliness {
    /// What speaks against this commit in either of two readings.
    #[must_use]
    pub fn and(&self, other: &Self, head: &Sha) -> Self {
        let parts = |clean: &Self| match clean {
            Self::Clean(its) if its == head => (Vec::new(), Vec::new()),
            Self::Clean(_) => (Vec::new(), vec![Gap::NotReadYet]),
            Self::NotClean { flaws, gaps } => (flaws.clone(), gaps.clone()),
            Self::Unknown(gaps) => (Vec::new(), gaps.clone()),
        };
        let ((flaws, gaps), (others, more)) = (parts(self), parts(other));
        let flaws = in_order(flaws.into_iter().chain(others));
        judged(flaws, in_order(gaps.into_iter().chain(more)), head)
    }

    /// Whether nothing was left out for which there was no time or no right.
    pub fn is_read_whole(&self) -> bool {
        match self {
            Self::Clean(_) => true,
            Self::NotClean { gaps, .. } | Self::Unknown(gaps) => has_read_all(gaps),
        }
    }
}

/// Something that somebody has to fix. The most important one is first.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Flaw {
    Conflict,
    CheckFailed(String),
    /// Nobody knows how it would have ended, so it has to start again.
    CheckCancelled(String),
    /// A newer run of the workflow can't replace this one, for example because
    /// both came from a push. Only the same run can clear it.
    FailedInRun {
        check: String,
        workflow: Option<String>,
        run: u64,
    },
    OpenAiRemark(RemarkId),
}

/// What to do about a gap. How long to wait is up to the caller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NextStep {
    /// It passes by itself.
    Wait,
    /// It is normal for a short time, for example after a push. Do what the
    /// text says, look again later, and ask a person if it is still there.
    LookAgain,
    AskPerson,
}

/// Something that is missing as proof. The most important one is first: what
/// makes the others doubtful, then what needs a person, then what takes time.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Gap {
    NotReadYet,
    ChecksNotReadable,
    /// What could not be read, such as `the rules of shop/pay`.
    SourceFailed(String),
    /// What there is too much of, such as `comments`.
    MoreThanWeRead(String),
    /// The changed file.
    ChecksChanged(String),
    /// A check that didn't pass, and that a newer attempt skipped or may have
    /// left out.
    MaybeReplaced(String),
    RequiredUnknown,
    RequiredMissing(String),
    /// A check with a required name, maybe from the wrong app.
    RequiredAppUnknown(String),
    NoCheckRan,
    /// A check with a state that cruisectl doesn't know.
    CheckUnclear(String),
    /// A check that waits until somebody approves its deployment.
    ApprovalPending(String),
    /// An AI remark with a fix that may not be in the branch.
    FixUnconfirmed(RemarkId),
    /// A review of an AI that nothing proves to be a real one, and its first line.
    AiReviewUnclear {
        who: String,
        says: String,
    },
    /// Whose newest review is about an older commit.
    AiReviewOutdated(String),
    /// Whether the user may merge.
    RightUnknown,
    /// Whether there is a merge queue, and whether this is in it.
    QueueUnknown,
    /// GitHub says something about merging that cruisectl doesn't know.
    MergeStateUnclear,
    /// A check that was cancelled in this run, and that every newer attempt only
    /// skipped. Starting the run again shows how it ends.
    CancelledThenSkipped {
        check: String,
        run: u64,
    },
    /// GitHub stopped waiting for the result.
    CheckStale(String),
    StillRunning(String),
    /// Who has not finished the review.
    AiReviewPending(String),
    MergeStatePending,
}

pub fn cleanliness(e: &Evidence) -> Cleanliness {
    let checks = weigh(e.checks.clone());
    let runs = runs_to_explain(e, &checks);
    let flaws = in_order(flaws(e, &checks, &runs));
    let gaps = in_order(gaps(e, &checks, &runs));
    judged(flaws, gaps, &e.head)
}

fn judged(flaws: Vec<Flaw>, gaps: Vec<Gap>, head: &Sha) -> Cleanliness {
    if !flaws.is_empty() {
        Cleanliness::NotClean { flaws, gaps }
    } else if !gaps.is_empty() {
        Cleanliness::Unknown(gaps)
    } else {
        Cleanliness::Clean(head.clone())
    }
}

fn flaws(e: &Evidence, checks: &Weighed, runs: &Weighed) -> Vec<Flaw> {
    let conflict = (e.conflict == Some(true)).then_some(Flaw::Conflict);
    let failed = checks
        .counted
        .iter()
        .chain(&runs.counted)
        .filter(|check| check.state.outcome() == Outcome::Failed)
        .map(|check| match check.state {
            CheckState::Cancelled => Flaw::CheckCancelled(check.name.clone()),
            _ => Flaw::CheckFailed(check.name.clone()),
        });
    let open = e
        .ai_remarks
        .iter()
        .filter(|remark| standing(remark) == Standing::Open)
        .map(|remark| Flaw::OpenAiRemark(remark.id.clone()));
    let only_by_rerun = checks.only_by_rerun.iter().chain(&runs.only_by_rerun);
    conflict
        .into_iter()
        .chain(failed)
        .chain(only_by_rerun.map(failed_in_run))
        .chain(open)
        .collect()
}

fn failed_in_run(check: &Check) -> Flaw {
    let name = check.name.clone();
    match check.run {
        Some(run) => Flaw::FailedInRun {
            check: name,
            workflow: check.workflow.clone(),
            run,
        },
        None => Flaw::CheckFailed(name),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Standing {
    Open,
    /// It has a fix, but maybe not in this branch.
    Unconfirmed,
    Settled,
}

fn standing(remark: &AiRemark) -> Standing {
    let answer = remark.answer.as_ref();
    answer.map_or(Standing::Open, |answer| standing_after(remark.kind, answer))
}

fn standing_after(kind: RemarkKind, answer: &Answered) -> Standing {
    let is_settled = match answer {
        Answered::Resolved => true,
        Answered::Seen => kind == RemarkKind::Summary,
        Answered::Rejected(reason) => !is_blank(reason),
        Answered::Fixed { commit, in_branch } => match in_branch {
            None if !is_blank(&commit.0) => return Standing::Unconfirmed,
            is_in => *is_in == Some(true) && !is_blank(&commit.0),
        },
    };
    if is_settled {
        Standing::Settled
    } else {
        Standing::Open
    }
}

fn is_blank(text: &str) -> bool {
    clean(text).trim().is_empty()
}

fn gaps(e: &Evidence, checks: &Weighed, runs: &Weighed) -> Vec<Gap> {
    let unread = is_blank(&e.head.0).then_some(Gap::NotReadYet);
    let known: Vec<Gap> = e.gaps.iter().cloned().chain(unread).collect();
    let pending = e.conflict.is_none().then_some(Gap::MergeStatePending);
    let changed = e.changed_checks.iter().cloned().map(Gap::ChecksChanged);
    let unconfirmed = e
        .ai_remarks
        .iter()
        .filter(|remark| standing(remark) == Standing::Unconfirmed)
        .map(|remark| Gap::FixUnconfirmed(remark.id.clone()));
    let no_runs = e.runs.is_none();
    let no_runs = no_runs.then(|| Gap::SourceFailed("workflow runs".into()));
    let of_required = gaps_of_required(&e.required, &checks.all(), &known);
    let none_ran = has_read_all(&known) && has_none_run(checks);
    [known, unproven(checks), unproven(runs), of_required]
        .concat()
        .into_iter()
        .chain(none_ran.then_some(Gap::NoCheckRan))
        .chain(pending)
        .chain(changed)
        .chain(unconfirmed)
        .chain(no_runs)
        .collect()
}

fn has_none_run(checks: &Weighed) -> bool {
    let nothing_to_do = |check: &Check| check.state.outcome() == Outcome::NothingToDo;
    checks.all().iter().all(nothing_to_do)
}

fn unproven(checks: &Weighed) -> Vec<Gap> {
    let of_state = checks.counted.iter().filter_map(|check| {
        let name = check.name.clone();
        match check.state.outcome() {
            Outcome::Unfinished => Some(Gap::StillRunning(name)),
            Outcome::Stale => Some(Gap::CheckStale(name)),
            Outcome::NeedsApproval => Some(Gap::ApprovalPending(name)),
            Outcome::Unclear => Some(Gap::CheckUnclear(name)),
            Outcome::Passed | Outcome::NothingToDo | Outcome::Failed => None,
        }
    });
    of_state.chain(maybe_replaced(checks)).collect()
}

fn gaps_of_required(required: &[Required], checks: &[Check], known: &[Gap]) -> Vec<Gap> {
    let need_unknown = checks.iter().any(|check| check.need == Need::Unknown);
    let absent = required.iter().filter_map(|required| {
        let name = required.name.clone();
        match required.presence(checks) {
            Presence::Missing if has_read_all(known) => Some(Gap::RequiredMissing(name)),
            Presence::AppUnknown => Some(Gap::RequiredAppUnknown(name)),
            Presence::Missing | Presence::There => None,
        }
    });
    absent
        .chain(need_unknown.then_some(Gap::RequiredUnknown))
        .collect()
}

impl Gap {
    pub fn next_step(&self) -> NextStep {
        match self {
            Self::NotReadYet
            | Self::StillRunning(_)
            | Self::AiReviewPending(_)
            | Self::MergeStatePending => NextStep::Wait,
            Self::SourceFailed(_)
            | Self::RequiredMissing(_)
            | Self::NoCheckRan
            | Self::CancelledThenSkipped { .. }
            | Self::CheckStale(_) => NextStep::LookAgain,
            Self::ChecksNotReadable
            | Self::MoreThanWeRead(_)
            | Self::ChecksChanged(_)
            | Self::RequiredUnknown
            | Self::CheckUnclear(_)
            | Self::ApprovalPending(_)
            | Self::FixUnconfirmed(_)
            | Self::AiReviewUnclear { .. }
            | Self::AiReviewOutdated(_)
            | Self::RightUnknown
            | Self::MaybeReplaced(_)
            | Self::RequiredAppUnknown(_)
            | Self::QueueUnknown
            | Self::MergeStateUnclear => NextStep::AskPerson,
        }
    }
}

mod answers;
mod later;
mod repeats;
mod runs;
mod text;

#[cfg(test)]
mod answer_tests;
#[cfg(test)]
mod hidden_tests;
#[cfg(test)]
mod later_tests;
#[cfg(test)]
mod random_tests;
#[cfg(test)]
mod repeats_tests;
#[cfg(test)]
mod run_tests;
#[cfg(test)]
mod skip_tests;
#[cfg(test)]
mod space_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod text_tests;
