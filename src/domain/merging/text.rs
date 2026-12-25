//! What a block tells the user.

use std::fmt;

use super::{MergeBlock, MergeState};
use crate::domain::Gap;
use crate::domain::checks::quoted;

impl MergeState {
    /// What GitHub would do, with every reason in one line.
    pub fn short(&self) -> String {
        match self {
            Self::Ready => "GitHub would merge this".into(),
            Self::Blocked { by, gaps } => {
                let maybe_more = (!gaps.is_empty()).then(|| "maybe more".into());
                let by = by.iter().map(MergeBlock::short).chain(maybe_more);
                format!("Blocked: {}", by.collect::<Vec<_>>().join(", "))
            }
            Self::Unknown(gaps) => {
                let gaps: Vec<_> = gaps.iter().map(Gap::short).collect();
                format!("Unknown: {}", gaps.join(", "))
            }
        }
    }
}

impl MergeBlock {
    pub fn short(&self) -> String {
        let text = match self {
            Self::NoRight => "you may not merge here",
            Self::InQueue => "in the merge queue already",
            Self::Draft => "still a draft",
            Self::Conflict => "conflicts",
            Self::Behind => "behind its target",
            Self::ChangesRequested => "changes wanted",
            Self::CheckFailed(name) => return format!("{} failed", quoted(name)),
            Self::CheckMissing(name) => return format!("{} hasn't started", quoted(name)),
            Self::CheckStale(name) => return format!("{} never ended", quoted(name)),
            Self::CheckNeedsApproval(name) => {
                return format!("{} needs an approval", quoted(name));
            }
            Self::NotSigned => "commits not signed",
            Self::OpenThreads(1) => "1 open thread",
            Self::OpenThreads(count) => return format!("{count} open threads"),
            Self::ReviewMissing => "an approval is missing",
            Self::CodeOwnerMissing => "a code owner hasn't approved",
            Self::LastPushNotApproved => "the last push isn't approved",
            Self::CheckRunning(name) => return format!("{} isn't finished", quoted(name)),
            Self::UnknownReason => "GitHub gives no reason",
        };
        text.into()
    }
}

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
