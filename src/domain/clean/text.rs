//! What a flaw or a gap tells the user.

use std::fmt;

use super::{Flaw, Gap};
use crate::domain::checks::quoted;

impl fmt::Display for Flaw {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Conflict => {
                f.write_str("The branch has conflicts with its target. Resolve them.")
            }
            Self::CheckFailed(name) => write!(
                f,
                "The check {} didn't pass. Open it to see why.",
                quoted(name)
            ),
            Self::CheckCancelled(name) => {
                write!(
                    f,
                    "The check {} was cancelled. Start it again.",
                    quoted(name)
                )
            }
            Self::FailedInRun {
                check,
                workflow,
                run,
            } => write!(
                f,
                "The check {} didn't pass in run {run} of the workflow {}, \
                 and a newer run doesn't replace that. \
                 Start run {run} again, or ask a person if it can't pass.",
                quoted(check),
                quoted(workflow.as_deref().unwrap_or_default())
            ),
            Self::OpenAiRemark(_) => {
                f.write_str("A comment of an AI is open. Fix it, or reject it with a reason.")
            }
        }
    }
}

impl fmt::Display for Gap {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            Self::MaybeReplaced(name) => format!(
                "The check {} didn't pass, and a newer attempt may have left it out. Look at both.",
                quoted(name)
            ),
            Self::CancelledThenSkipped { check, run } => format!(
                "The check {} was cancelled in run {run}, and newer attempts skipped it. \
                 Start run {run} again.",
                quoted(check)
            ),
            Self::RequiredAppUnknown(name) => format!(
                "It's unknown which app reports the required check {}. Look at it on GitHub.",
                quoted(name)
            ),
            Self::QueueUnknown => {
                "It's unknown whether there is a merge queue. Look at the pull request on GitHub."
                    .into()
            }
            Self::CheckStale(name) => format!(
                "GitHub stopped waiting for the check {}. Start it again.",
                quoted(name)
            ),
            Self::NotReadYet => "Not read from GitHub yet. Wait for the next sync.".into(),
            Self::ChecksNotReadable => {
                "The checks can't be read. Log in to GitHub with a token that may read them.".into()
            }
            Self::SourceFailed(what) => format!("Couldn't read {}. Sync again.", quoted(what)),
            Self::MoreThanWeRead(what) => format!(
                "There is more than cruisectl reads: {}. Look at the rest on GitHub.",
                quoted(what)
            ),
            Self::ChecksChanged(file) => format!(
                "This changes {}, which can weaken the checks. Look at that change.",
                quoted(file)
            ),
            Self::RequiredUnknown => {
                "It's unknown which checks are required. Look at the pull request on GitHub.".into()
            }
            Self::RequiredMissing(name) => format!(
                "The required check {} hasn't started. Find out what it waits for.",
                quoted(name)
            ),
            Self::NoCheckRan => "No check has really run. Start one, or test it yourself.".into(),
            Self::CheckUnclear(name) => format!(
                "The check {} has a state that cruisectl doesn't know. Look at it on GitHub.",
                quoted(name)
            ),
            Self::ApprovalPending(name) => format!(
                "The check {} waits for an approval. Approve it, or ask somebody who may.",
                quoted(name)
            ),
            Self::FixUnconfirmed(_) => {
                "It's unknown whether the branch has the fix for a comment of an AI. \
                 Look at the fix."
                    .into()
            }
            Self::AiReviewUnclear { who, says } => format!(
                "Nothing proves that {} has really reviewed this. It says: {}. \
                 Ask for a new review.",
                quoted(who),
                quoted(says)
            ),
            Self::AiReviewOutdated(who) => format!(
                "The review by {} is about an older commit. Ask for a new one.",
                quoted(who)
            ),
            Self::RightUnknown => {
                "It's unknown whether you may merge here. Look at the pull request on GitHub."
                    .into()
            }
            Self::MergeStateUnclear => "GitHub's answer about merging is new to cruisectl. \
                 Look at the pull request on GitHub."
                .into(),
            Self::StillRunning(name) => {
                format!("The check {} isn't finished. Wait for it.", quoted(name))
            }
            Self::AiReviewPending(who) => {
                format!("The review by {} isn't finished. Wait for it.", quoted(who))
            }
            Self::MergeStatePending => {
                "GitHub is still looking for conflicts. Wait a few seconds.".into()
            }
        };
        f.write_str(&text)
    }
}
