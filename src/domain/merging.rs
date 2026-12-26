//! Whether GitHub would merge a pull request, and what stops it. That says
//! nothing about whether it is clean.

use serde::{Deserialize, Serialize};

use super::checks::{Outcome, Presence, Weighed, has_open, has_read_all, in_order, weigh};
use super::clean::maybe_replaced;
use super::{Check, Gap, Need, Required};

/// What GitHub and the rules of the repo say about a merge.
#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "separate facts that can be combined freely"
)]
pub struct MergeFacts {
    pub status: MergeStatus,
    /// Whether the user may write to the repo. `None` if that is unknown.
    pub may_merge: Option<bool>,
    pub draft: bool,
    /// `None` while GitHub is still working it out.
    pub conflict: Option<bool>,
    pub review: ReviewDecision,
    /// What the repo demands. Without its rule, a fact below stops nothing.
    pub rules: Vec<Rule>,
    pub code_owner_missing: bool,
    pub last_push_unapproved: bool,
    pub unsigned_commits: bool,
    pub open_threads: u32,
    /// The checks of the newest commit; older attempts may be among them.
    pub checks: Vec<Check>,
    pub required: Vec<Required>,
    /// `None` if it is unknown whether there is one.
    pub queue: Option<MergeQueue>,
    /// What could not be read.
    pub gaps: Vec<Gap>,
}

/// GitHub's own summary, its `mergeStateStatus`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MergeStatus {
    /// Nothing stops the merge. This is not our "clean".
    Clean,
    HasHooks,
    /// A check that isn't required failed or runs.
    Unstable,
    Behind,
    /// A rule stops the merge. GitHub doesn't say which one.
    Blocked,
    Dirty,
    Draft,
    /// GitHub's `UNKNOWN`: it is still working it out.
    Calculating,
    /// A value that cruisectl doesn't know.
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReviewDecision {
    NotNeeded,
    Approved,
    Missing,
    ChangesRequested,
    /// A value that cruisectl doesn't know.
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MergeQueue {
    /// The target branch has no queue.
    Absent,
    /// It has one, and this pull request isn't in it.
    NotIn,
    In,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rule {
    CodeOwnerReview,
    LastPushApproval,
    ResolvedThreads,
    SignedCommits,
}

/// Neither the blocks nor the gaps of `Unknown` are ever empty. The most important
/// reason is first.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MergeState {
    /// It can be merged, or put into the merge queue if there is one.
    Ready,
    Blocked {
        by: Vec<MergeBlock>,
        gaps: Vec<Gap>,
    },
    Unknown(Vec<Gap>),
}

impl MergeState {
    /// What stops a merge in either of two readings.
    #[must_use]
    pub fn and(&self, other: &Self) -> Self {
        let parts = |state: &Self| match state {
            Self::Ready => (Vec::new(), Vec::new()),
            Self::Blocked { by, gaps } => (by.clone(), gaps.clone()),
            Self::Unknown(gaps) => (Vec::new(), gaps.clone()),
        };
        let ((by, gaps), (others, more)) = (parts(self), parts(other));
        judged(by.into_iter().chain(others), gaps.into_iter().chain(more))
    }
}

/// What stops a merge. The most important one is first: what makes the others
/// pointless, then what the author has to do, then what others have to do.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum MergeBlock {
    NoRight,
    InQueue,
    Draft,
    Conflict,
    Behind,
    ChangesRequested,
    CheckFailed(String),
    CheckMissing(String),
    /// GitHub stopped waiting for the result of a required check.
    CheckStale(String),
    /// A required check waits until somebody approves its deployment.
    CheckNeedsApproval(String),
    NotSigned,
    OpenThreads(u32),
    ReviewMissing,
    CodeOwnerMissing,
    LastPushNotApproved,
    CheckRunning(String),
    UnknownReason,
}

pub fn merge_state(f: &MergeFacts) -> MergeState {
    let (by, gaps) = if is_ready(f.status) {
        (blocks_despite_ready(f), doubts(f))
    } else {
        let checks = weigh(f.checks.clone());
        let gaps = [doubts(f), gaps_in_reasons(f, &checks)].concat();
        (all_blocks(f, &checks), gaps)
    };
    judged(by, gaps)
}

fn judged(
    by: impl IntoIterator<Item = MergeBlock>,
    gaps: impl IntoIterator<Item = Gap>,
) -> MergeState {
    let (by, gaps) = (in_order(by), in_order(gaps));
    if !by.is_empty() {
        MergeState::Blocked { by, gaps }
    } else if !gaps.is_empty() {
        MergeState::Unknown(gaps)
    } else {
        MergeState::Ready
    }
}

/// GitHub has weighed its own rules then, so they need no second look.
fn is_ready(status: MergeStatus) -> bool {
    matches!(
        status,
        MergeStatus::Clean | MergeStatus::HasHooks | MergeStatus::Unstable
    )
}

/// What stops a merge whatever the status says. GitHub also calls a pull
/// request fine that the user may only read.
fn blocks_despite_ready(f: &MergeFacts) -> Vec<MergeBlock> {
    let is_draft = f.draft || f.status == MergeStatus::Draft;
    let blocks = [
        (f.may_merge == Some(false), MergeBlock::NoRight),
        (f.queue == Some(MergeQueue::In), MergeBlock::InQueue),
        (is_draft, MergeBlock::Draft),
        (has_conflict(f), MergeBlock::Conflict),
    ];
    that_apply(blocks)
}

fn has_conflict(f: &MergeFacts) -> bool {
    f.conflict == Some(true) || f.status == MergeStatus::Dirty
}

fn that_apply<const N: usize>(blocks: [(bool, MergeBlock); N]) -> Vec<MergeBlock> {
    let applying = blocks.into_iter().filter(|(applies, _)| *applies);
    applying.map(|(_, block)| block).collect()
}

fn all_blocks(f: &MergeFacts, checks: &Weighed) -> Vec<MergeBlock> {
    let by = [
        blocks_despite_ready(f),
        blocks_by_rules(f),
        blocks_by_checks(f, checks),
    ]
    .concat();
    // GitHub doesn't count a missing right as a reason, so it explains nothing.
    let is_explained = by.iter().any(|block| *block != MergeBlock::NoRight);
    let unexplained = f.status == MergeStatus::Blocked && !is_explained;
    by.into_iter()
        .chain(unexplained.then_some(MergeBlock::UnknownReason))
        .collect()
}

fn blocks_by_rules(f: &MergeFacts) -> Vec<MergeBlock> {
    let breaks = |rule, is_broken| is_broken && f.rules.contains(&rule);
    that_apply([
        (f.status == MergeStatus::Behind, MergeBlock::Behind),
        (
            f.review == ReviewDecision::ChangesRequested,
            MergeBlock::ChangesRequested,
        ),
        (
            f.review == ReviewDecision::Missing,
            MergeBlock::ReviewMissing,
        ),
        (
            breaks(Rule::CodeOwnerReview, f.code_owner_missing),
            MergeBlock::CodeOwnerMissing,
        ),
        (
            breaks(Rule::LastPushApproval, f.last_push_unapproved),
            MergeBlock::LastPushNotApproved,
        ),
        (
            breaks(Rule::ResolvedThreads, f.open_threads > 0),
            MergeBlock::OpenThreads(f.open_threads),
        ),
        (
            breaks(Rule::SignedCommits, f.unsigned_commits),
            MergeBlock::NotSigned,
        ),
    ])
}

fn blocks_by_checks(f: &MergeFacts, checks: &Weighed) -> Vec<MergeBlock> {
    let all = checks.all();
    let is_missing = |required: &&Required| {
        has_read_all(&f.gaps) && required.presence(&all) == Presence::Missing
    };
    let missing = f.required.iter().filter(is_missing);
    checks
        .counted
        .iter()
        .chain(&checks.only_by_rerun)
        .filter(|check| need(f, check) == Need::Required)
        .filter_map(|check| {
            let name = check.name.clone();
            match check.state.outcome() {
                Outcome::Failed => Some(MergeBlock::CheckFailed(name)),
                Outcome::Unfinished => Some(MergeBlock::CheckRunning(name)),
                Outcome::Stale => Some(MergeBlock::CheckStale(name)),
                Outcome::NeedsApproval => Some(MergeBlock::CheckNeedsApproval(name)),
                Outcome::Passed | Outcome::NothingToDo | Outcome::Unclear => None,
            }
        })
        .chain(missing.map(|required| MergeBlock::CheckMissing(required.name.clone())))
        .collect()
}

fn need(f: &MergeFacts, check: &Check) -> Need {
    let met = || f.required.iter().map(|required| required.is_met_by(check));
    if met().any(|met| met == Some(true)) {
        Need::Required
    } else if check.need == Need::Optional && met().any(|met| met.is_none()) {
        Need::Unknown
    } else {
        check.need
    }
}

/// What keeps us from believing GitHub's status.
fn doubts(f: &MergeFacts) -> Vec<Gap> {
    let is_pending = f.status == MergeStatus::Calculating || f.conflict.is_none();
    let pending = is_pending && !has_conflict(f);
    let given = f.gaps.iter().filter(|gap| bearing(gap) == Bearing::Answer);
    // It says that a check failed or runs, and there has to be one.
    let is_unexplained = f.status == MergeStatus::Unstable && !has_open(&f.checks);
    let is_unclear = f.status == MergeStatus::Other || is_unexplained;
    given
        .cloned()
        .chain(pending.then_some(Gap::MergeStatePending))
        .chain(is_unclear.then_some(Gap::MergeStateUnclear))
        .chain(f.may_merge.is_none().then_some(Gap::RightUnknown))
        .chain(f.queue.is_none().then_some(Gap::QueueUnknown))
        .collect()
}

/// Why the reasons for a block may be incomplete.
fn gaps_in_reasons(f: &MergeFacts, checks: &Weighed) -> Vec<Gap> {
    let given = f.gaps.iter().filter(|gap| bearing(gap) == Bearing::Reasons);
    let failed_before = &checks.only_by_rerun;
    let of_checks = checks.counted.iter().chain(failed_before);
    let of_checks = of_checks.filter_map(|check| {
        let outcome = check.state.outcome();
        match need(f, check) {
            Need::Required if outcome == Outcome::Unclear => {
                Some(Gap::CheckUnclear(check.name.clone()))
            }
            Need::Unknown if outcome >= Outcome::Failed => Some(Gap::RequiredUnknown),
            Need::Required | Need::Optional | Need::Unknown => None,
        }
    });
    let maybe = maybe_replaced(&checks.only(|check| need(f, check) != Need::Optional));
    let all = checks.all();
    let app_unknown = |required: &&Required| required.presence(&all) == Presence::AppUnknown;
    let of_apps = f.required.iter().filter(app_unknown);
    let review = (f.review == ReviewDecision::Other).then_some(Gap::MergeStateUnclear);
    given
        .cloned()
        .chain(of_checks)
        .chain(maybe)
        .chain(of_apps.map(|required| Gap::RequiredAppUnknown(required.name.clone())))
        .chain(review)
        .collect()
}

/// What a gap makes doubtful about merging.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Bearing {
    Answer,
    /// Only why GitHub says no.
    Reasons,
    /// It only matters for "clean".
    Nothing,
}

fn bearing(gap: &Gap) -> Bearing {
    match gap {
        Gap::NotReadYet
        | Gap::SourceFailed(_)
        | Gap::RightUnknown
        | Gap::QueueUnknown
        | Gap::MergeStateUnclear
        | Gap::MergeStatePending => Bearing::Answer,
        Gap::ChecksNotReadable
        | Gap::MoreThanWeRead(_)
        | Gap::MaybeReplaced(_)
        | Gap::CancelledThenSkipped { .. }
        | Gap::RequiredUnknown
        | Gap::RequiredMissing(_)
        | Gap::RequiredAppUnknown(_)
        | Gap::CheckStale(_)
        | Gap::CheckUnclear(_)
        | Gap::ApprovalPending(_)
        | Gap::StillRunning(_) => Bearing::Reasons,
        Gap::ChecksChanged(_)
        | Gap::NoCheckRan
        | Gap::AiReviewPending(_)
        | Gap::FixUnconfirmed(_)
        | Gap::AiReviewUnclear { .. }
        | Gap::AiReviewOutdated(_) => Bearing::Nothing,
    }
}

mod text;

#[cfg(test)]
mod reason_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod text_tests;
