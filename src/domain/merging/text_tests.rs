//! What a block tells the user.

use super::*;

/// Every block and its text.
fn blocks_with_texts() -> Vec<(MergeBlock, &'static str)> {
    use MergeBlock::*;
    let build = || String::from("build");
    vec![
        (NoRight, "You may not merge here. Ask somebody who may."),
        (InQueue, "This is in the merge queue already. Wait for it."),
        (Draft, "This is still a draft. Mark it as ready first."),
        (
            Conflict,
            "The branch has conflicts with its target. Resolve them.",
        ),
        (Behind, "The branch is behind its target. Update it."),
        (
            ChangesRequested,
            "A reviewer wants changes. Make them and ask again.",
        ),
        (
            CheckFailed(build()),
            "The required check \"build\" didn't pass. Open it to see why.",
        ),
        (
            CheckMissing(build()),
            "The required check \"build\" hasn't started. Find out what it waits for.",
        ),
        (
            CheckStale(build()),
            "GitHub stopped waiting for the required check \"build\". Start it again.",
        ),
        (
            CheckNeedsApproval(build()),
            "The required check \"build\" waits for an approval. Approve it, or ask somebody who may.",
        ),
        (
            NotSigned,
            "Not every commit is signed. Sign them and push again.",
        ),
        (OpenThreads(1), "1 thread is open. Resolve it."),
        (OpenThreads(2), "2 threads are open. Resolve them."),
        (ReviewMissing, "An approval is missing. Ask for a review."),
        (
            CodeOwnerMissing,
            "A code owner hasn't approved this. Ask one for a review.",
        ),
        (
            LastPushNotApproved,
            "Nobody has approved the last push. Ask for another review.",
        ),
        (
            CheckRunning(build()),
            "The required check \"build\" isn't finished. Wait for it.",
        ),
        (
            UnknownReason,
            "GitHub blocks this and gives no reason. Look at the pull request on GitHub.",
        ),
    ]
}

#[test]
fn a_block_says_what_to_do() {
    for (block, text) in blocks_with_texts() {
        assert_eq!(block.to_string(), text);
    }
}
