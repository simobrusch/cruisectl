//! What a block tells the user.

use std::fmt;

use super::MergeBlock;
use crate::domain::checks::quoted;

impl fmt::Display for MergeBlock {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            Self::NoRight => "You may not merge here. Ask somebody who may.",
            Self::InQueue => "This is in the merge queue already. Wait for it.",
            Self::CheckStale(name) => {
                let name = quoted(name);
                return write!(
                    f,
                    "GitHub stopped waiting for the required check {name}. Start it again."
                );
            }
            Self::Draft => "This is still a draft. Mark it as ready first.",
            Self::Conflict => "The branch has conflicts with its target. Resolve them.",
            Self::Behind => "The branch is behind its target. Update it.",
            Self::ChangesRequested => "A reviewer wants changes. Make them and ask again.",
            Self::CheckFailed(name) => {
                let name = quoted(name);
                return write!(
                    f,
                    "The required check {name} didn't pass. Open it to see why."
                );
            }
            Self::CheckMissing(name) => {
                let name = quoted(name);
                return write!(
                    f,
                    "The required check {name} hasn't started. Find out what it waits for."
                );
            }
            Self::CheckNeedsApproval(name) => {
                let name = quoted(name);
                return write!(
                    f,
                    "The required check {name} waits for an approval. \
                     Approve it, or ask somebody who may."
                );
            }
            Self::NotSigned => "Not every commit is signed. Sign them and push again.",
            Self::OpenThreads(1) => "1 thread is open. Resolve it.",
            Self::OpenThreads(count) => {
                return write!(f, "{count} threads are open. Resolve them.");
            }
            Self::ReviewMissing => "An approval is missing. Ask for a review.",
            Self::CodeOwnerMissing => "A code owner hasn't approved this. Ask one for a review.",
            Self::LastPushNotApproved => {
                "Nobody has approved the last push. Ask for another review."
            }
            Self::CheckRunning(name) => {
                let name = quoted(name);
                return write!(f, "The required check {name} isn't finished. Wait for it.");
            }
            Self::UnknownReason => {
                "GitHub blocks this and gives no reason. Look at the pull request on GitHub."
            }
        };
        f.write_str(text)
    }
}
