//! What an error of Git means for a step.

use super::without_stop;
use crate::engine::works::Failure;
use crate::git::{Busy, GitError, Refused, brought_back};

const NOT_TESTED: &str = "The files have changed since the tests ran. Take the work over and hand it \
     back, so that they run again";

/// The end of a text about something that the user can also leave as it is.
pub(super) const OR_DROP: &str = ", or drop this work";

/// The same for a session with an agent, which has no work that could be dropped.
pub(super) fn without_work(mut failure: Failure) -> Failure {
    if let Some(why) = failure.why.strip_suffix(OR_DROP) {
        failure.why = why.into();
    }
    failure
}

/// The user has to do something before another try helps.
pub(super) fn question(why: impl Into<String>) -> Failure {
    Failure {
        why: why.into(),
        again: false,
    }
}

pub(super) fn failed(error: GitError) -> Failure {
    let again = may_pass(&error);
    let why = match error {
        GitError::Refused(Refused::NotTested) => NOT_TESTED.into(),
        // Nobody can say yes to it here, but a commit that is there already is fine.
        GitError::Deleted(branches) => format!(
            "{} Push it yourself if you want that, then go on",
            brought_back(&branches)
        ),
        GitError::Refused(Refused::Rewritten(commit)) => format!(
            "The branch was rewritten: the commit {commit} is no longer part of it. Put it \
             back{OR_DROP}"
        ),
        // The next try undoes the merge first.
        GitError::Refused(Refused::Unfinished(why)) => format!(
            "Only a part of the files could be written. {}",
            without_stop(&why.to_string())
        ),
        GitError::Refused(Refused::MergeCutOff) => {
            "The merge of the main branch was cut off".into()
        }
        other => without_stop(&other.to_string()),
    };
    Failure { why, again }
}

/// Whether it can be over in a while, or the next look says better what it is.
fn may_pass(error: &GitError) -> bool {
    if let GitError::Refused(Refused::Unfinished(why)) = error {
        return may_pass(why);
    }
    matches!(
        error,
        GitError::TimedOut
            | GitError::TookTooLong(_)
            | GitError::RemoteTooSlow
            | GitError::StoreBusy
            | GitError::PushCut(_)
            | GitError::InUse(_)
            | GitError::AlreadyWorking
            | GitError::Busy(Busy::GitRunning)
            | GitError::Refused(Refused::Touched(_) | Refused::MergeCutOff)
            | GitError::Rejected(_)
            | GitError::Failed(_)
            | GitError::File { .. }
    )
}
