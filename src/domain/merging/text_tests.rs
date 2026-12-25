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

#[test]
fn one_line_has_every_block() {
    let blocked = |by: &[MergeBlock], gaps: &[Gap]| MergeState::Blocked {
        by: by.to_vec(),
        gaps: gaps.to_vec(),
    };
    let build = || String::from("bu\u{202e}ild");
    for (state, text) in [
        (MergeState::Ready, "GitHub would merge this"),
        (
            blocked(&[MergeBlock::Draft, MergeBlock::Conflict], &[]),
            "Blocked: still a draft, conflicts",
        ),
        (
            blocked(
                &[
                    MergeBlock::CheckFailed(build()),
                    MergeBlock::OpenThreads(1),
                    MergeBlock::ReviewMissing,
                ],
                &[],
            ),
            "Blocked: \"build\" failed, 1 open thread, an approval is missing",
        ),
        // What nobody knows may stop it too.
        (
            blocked(&[MergeBlock::OpenThreads(2)], &[Gap::RequiredUnknown]),
            "Blocked: 2 open threads, maybe more",
        ),
        (
            MergeState::Unknown(vec![Gap::QueueUnknown, Gap::MergeStatePending]),
            "Unknown: merge queue unknown, conflicts not known yet",
        ),
    ] {
        assert_eq!(state.short(), text);
    }
}

#[test]
fn every_block_has_a_short_text_of_its_own() {
    let blocks = blocks_with_texts();
    let mut texts: Vec<_> = blocks.iter().map(|(block, _)| block.short()).collect();
    texts.sort_unstable();
    texts.dedup();
    assert_eq!(texts.len(), blocks.len());
}
