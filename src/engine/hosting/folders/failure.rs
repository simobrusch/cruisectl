//! What an error of Git means for a step.

use super::without_stop;
use crate::engine::works::Failure;
use crate::git::{Busy, GitError, Refused};

const NOT_TESTED: &str = "The files have changed since the tests ran. Take the work over and hand it \
     back, so that they run again";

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
        deleted @ GitError::Deleted(_) => {
            let why = deleted.to_string();
            let why = why.strip_suffix("Push again if you want it.");
            format!(
                "{}Push it yourself if you want that, then go on",
                why.unwrap_or_default()
            )
        }
        other => without_stop(&other.to_string()),
    };
    Failure { why, again }
}

/// Whether it can be over in a while, or the next look says better what it is.
fn may_pass(error: &GitError) -> bool {
    matches!(
        error,
        GitError::TimedOut
            | GitError::RemoteTooSlow
            | GitError::StoreBusy
            | GitError::PushCut(_)
            | GitError::InUse(_)
            | GitError::AlreadyWorking
            | GitError::Busy(Busy::GitRunning)
            | GitError::Refused(Refused::Touched(_))
            | GitError::Rejected(_)
            | GitError::Failed(_)
            | GitError::File { .. }
    )
}
