//! Fails to compile when GitHub gets a new variant. Then add it to the samples in
//! `github.rs`.

use crate::domain::*;

const _: fn(Verdict, RunState, Link, PrState, RepoRight) = |verdict, run, link, state, right| {
    match verdict {
        Verdict::Waiting
        | Verdict::Approved
        | Verdict::ChangesRequested
        | Verdict::Commented
        | Verdict::Dismissed => {}
    }
    match run {
        RunState::Queued
        | RunState::Running
        | RunState::Passed
        | RunState::Failed
        | RunState::WaitingForApproval
        | RunState::Cancelled
        | RunState::Skipped
        | RunState::TimedOut
        | RunState::ActionRequired
        | RunState::StartupFailure
        | RunState::Neutral
        | RunState::Stale
        | RunState::Other => {}
    }
    match link {
        Link::Manual | Link::Branch | Link::Title | Link::Guess | Link::None => {}
    }
    match state {
        PrState::Open | PrState::Merged(_) | PrState::Closed(_) => {}
    }
    match right {
        RepoRight::Unknown
        | RepoRight::Read
        | RepoRight::Triage
        | RepoRight::Write
        | RepoRight::Maintain
        | RepoRight::Admin => {}
    }
};

const _: fn(CheckState, Need, Flaw) = |check, need, flaw| {
    match check {
        CheckState::Waiting
        | CheckState::Running
        | CheckState::Passed
        | CheckState::Skipped
        | CheckState::Neutral
        | CheckState::Failed
        | CheckState::TimedOut
        | CheckState::Cancelled
        | CheckState::ActionRequired
        | CheckState::StartupFailure
        | CheckState::AwaitingApproval
        | CheckState::Stale
        | CheckState::Other => {}
    }
    match need {
        Need::Required | Need::Optional | Need::Unknown => {}
    }
    match flaw {
        Flaw::Conflict
        | Flaw::CheckFailed(_)
        | Flaw::CheckCancelled(_)
        | Flaw::FailedInRun { .. }
        | Flaw::OpenAiRemark(_) => {}
    }
};

const _: fn(Gap) = |gap| match gap {
    Gap::NotReadYet
    | Gap::ChecksNotReadable
    | Gap::SourceFailed(_)
    | Gap::MoreThanWeRead(_)
    | Gap::ChecksChanged(_)
    | Gap::MaybeReplaced(_)
    | Gap::RequiredUnknown
    | Gap::RequiredMissing(_)
    | Gap::RequiredAppUnknown(_)
    | Gap::NoCheckRan
    | Gap::CheckUnclear(_)
    | Gap::ApprovalPending(_)
    | Gap::FixUnconfirmed(_)
    | Gap::AiReviewUnclear { .. }
    | Gap::AiReviewOutdated(_)
    | Gap::RightUnknown
    | Gap::QueueUnknown
    | Gap::MergeStateUnclear
    | Gap::CancelledThenSkipped { .. }
    | Gap::CheckStale(_)
    | Gap::StillRunning(_)
    | Gap::AiReviewPending(_)
    | Gap::MergeStatePending => {}
};

const _: fn(MergeBlock) = |block| match block {
    MergeBlock::NoRight
    | MergeBlock::InQueue
    | MergeBlock::Draft
    | MergeBlock::Conflict
    | MergeBlock::Behind
    | MergeBlock::ChangesRequested
    | MergeBlock::CheckFailed(_)
    | MergeBlock::CheckMissing(_)
    | MergeBlock::CheckStale(_)
    | MergeBlock::CheckNeedsApproval(_)
    | MergeBlock::NotSigned
    | MergeBlock::OpenThreads(_)
    | MergeBlock::ReviewMissing
    | MergeBlock::CodeOwnerMissing
    | MergeBlock::LastPushNotApproved
    | MergeBlock::CheckRunning(_)
    | MergeBlock::UnknownReason => {}
};
