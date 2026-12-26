//! What can be changed on GitHub. Each file sends its deeds and also knows how to
//! find one again whose answer got lost.

use super::error::Failed;
use super::reader::{Hands, Reader};
use crate::domain::{Deed, Made};
use crate::ports::{Found, Sent};

pub(super) mod about;
mod copilot;
mod deploy;
mod describe;
#[cfg(test)]
mod fixture;
#[cfg(test)]
mod late;
mod merge;
mod now;
pub(super) mod open;
mod retitle;
mod review;
mod runs;
mod talk;

/// Sends the deed once.
pub(super) async fn make(hands: &Hands<'_>, deed: &Deed) -> Result<Made, Failed> {
    match deed {
        Deed::Link { .. }
        | Deed::ForgetLink { .. }
        | Deed::Answer { .. }
        | Deed::ForgetAnswer { .. } => Err(stays_here()),
        Deed::Comment { .. } | Deed::Reply { .. } | Deed::Resolve { .. } => {
            talk::make(hands, deed).await
        }
        Deed::Open { .. } => open::make(hands, deed).await,
        Deed::Describe { .. } => describe::make(hands, deed).await,
        Deed::Retitle { .. } => retitle::make(hands, deed).await,
        Deed::Review { .. } | Deed::SetDraft { .. } | Deed::AskReviewers { .. } => {
            review::make(hands, deed).await
        }
        Deed::AskCopilot { .. } => copilot::make(hands, deed).await,
        Deed::Merge { .. } | Deed::DeleteBranch { .. } => merge::make(hands, deed).await,
        Deed::Rerun { .. } | Deed::Cancel { .. } | Deed::Start { .. } => {
            runs::make(hands, deed).await
        }
        Deed::Deploy { .. } => deploy::make(hands, deed).await,
    }
}

/// Looks for a deed that was sent. It gets nothing that could send it
/// again.
pub(super) async fn find(on: &Reader, deed: &Deed, sent: &Sent) -> Result<Found, Failed> {
    match deed {
        Deed::Link { .. }
        | Deed::ForgetLink { .. }
        | Deed::Answer { .. }
        | Deed::ForgetAnswer { .. } => Err(stays_here()),
        Deed::Comment { .. } | Deed::Reply { .. } | Deed::Resolve { .. } => {
            talk::find(on, deed, sent).await
        }
        Deed::Open { .. } => open::find(on, deed, sent).await,
        Deed::Describe { .. } => describe::find(on, deed, sent).await,
        Deed::Retitle { .. } => retitle::find(on, deed, sent).await,
        Deed::Review { .. } | Deed::SetDraft { .. } | Deed::AskReviewers { .. } => {
            review::find(on, deed, sent).await
        }
        Deed::AskCopilot { .. } => copilot::find(on, deed, sent).await,
        Deed::Merge { .. } | Deed::DeleteBranch { .. } => merge::find(on, deed, sent).await,
        Deed::Rerun { .. } | Deed::Cancel { .. } | Deed::Start { .. } => {
            runs::find(on, deed, sent).await
        }
        Deed::Deploy { .. } => deploy::find(on, deed, sent).await,
    }
}

fn stays_here() -> Failed {
    Failed::NotSent("This stays on your computer and is nothing for GitHub.".into())
}
