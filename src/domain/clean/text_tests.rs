//! What a flaw or a gap tells the user.

use super::*;

/// Every gap in its order, what to do about it, and its text.
pub fn gaps_with_texts() -> Vec<(Gap, NextStep, &'static str)> {
    [first_gaps_with_texts(), later_gaps_with_texts()].concat()
}

fn first_gaps_with_texts() -> Vec<(Gap, NextStep, &'static str)> {
    use Gap::*;
    use NextStep::*;
    let x = || String::from("x");
    vec![
        (
            NotReadYet,
            Wait,
            "Not read from GitHub yet. Wait for the next sync.",
        ),
        (
            ChecksNotReadable,
            AskPerson,
            "The checks can't be read. Log in to GitHub with a token that may read them.",
        ),
        (
            SourceFailed(x()),
            LookAgain,
            "Couldn't read \"x\". Sync again.",
        ),
        (
            MoreThanWeRead(x()),
            AskPerson,
            "There is more than cruisectl reads: \"x\". Look at the rest on GitHub.",
        ),
        (
            ChecksChanged(x()),
            AskPerson,
            "This changes \"x\", which can weaken the checks. Look at that change.",
        ),
        (
            MaybeReplaced(x()),
            AskPerson,
            "The check \"x\" didn't pass, and a newer attempt may have left it out. Look at both.",
        ),
        (
            RequiredUnknown,
            AskPerson,
            "It's unknown which checks are required. Look at the pull request on GitHub.",
        ),
        (
            RequiredMissing(x()),
            LookAgain,
            "The required check \"x\" hasn't started. Find out what it waits for.",
        ),
        (
            RequiredAppUnknown(x()),
            AskPerson,
            "It's unknown which app reports the required check \"x\". Look at it on GitHub.",
        ),
        (
            NoCheckRan,
            LookAgain,
            "No check has really run. Start one, or test it yourself.",
        ),
    ]
}

fn later_gaps_with_texts() -> Vec<(Gap, NextStep, &'static str)> {
    use Gap::*;
    use NextStep::*;
    let x = || String::from("x");
    vec![
        (
            CheckUnclear(x()),
            AskPerson,
            "The check \"x\" has a state that cruisectl doesn't know. Look at it on GitHub.",
        ),
        (
            ApprovalPending(x()),
            AskPerson,
            "The check \"x\" waits for an approval. Approve it, or ask somebody who may.",
        ),
        (
            FixUnconfirmed(RemarkId(x())),
            AskPerson,
            "It's unknown whether the branch has the fix for a comment of an AI. Look at the fix.",
        ),
        (
            AiReviewUnclear {
                who: x(),
                says: "I couldn't\nreview this.".into(),
            },
            AskPerson,
            "Nothing proves that \"x\" has really reviewed this. \
             It says: \"I couldn't review this.\". Ask for a new review.",
        ),
        (
            AiReviewOutdated(x()),
            AskPerson,
            "The review by \"x\" is about an older commit. Ask for a new one.",
        ),
        (
            RightUnknown,
            AskPerson,
            "It's unknown whether you may merge here. Look at the pull request on GitHub.",
        ),
        (
            QueueUnknown,
            AskPerson,
            "It's unknown whether there is a merge queue. Look at the pull request on GitHub.",
        ),
        (
            MergeStateUnclear,
            AskPerson,
            "GitHub's answer about merging is new to cruisectl. \
             Look at the pull request on GitHub.",
        ),
        (
            CancelledThenSkipped { check: x(), run: 7 },
            LookAgain,
            "The check \"x\" was cancelled in run 7, and newer attempts skipped it. \
             Start run 7 again.",
        ),
        (
            CheckStale(x()),
            LookAgain,
            "GitHub stopped waiting for the check \"x\". Start it again.",
        ),
        (
            StillRunning(x()),
            Wait,
            "The check \"x\" isn't finished. Wait for it.",
        ),
        (
            AiReviewPending(x()),
            Wait,
            "The review by \"x\" isn't finished. Wait for it.",
        ),
        (
            MergeStatePending,
            Wait,
            "GitHub is still looking for conflicts. Wait a few seconds.",
        ),
    ]
}

#[test]
fn a_gap_says_what_is_missing_and_what_to_do_about_it() {
    for (gap, step, text) in gaps_with_texts() {
        assert_eq!(gap.to_string(), text);
        assert_eq!(gap.next_step(), step, "{gap:?}");
    }
}

#[test]
fn a_flaw_says_what_to_fix() {
    let cases = [
        (
            Flaw::Conflict,
            "The branch has conflicts with its target. Resolve them.",
        ),
        (
            Flaw::CheckFailed("li\u{1b}nt".into()),
            "The check \"lint\" didn't pass. Open it to see why.",
        ),
        (
            Flaw::CheckCancelled("lint".into()),
            "The check \"lint\" was cancelled. Start it again.",
        ),
        (
            Flaw::FailedInRun {
                check: "lint".into(),
                workflow: Some("ci".into()),
                run: 7,
            },
            "The check \"lint\" didn't pass in run 7 of the workflow \"ci\", \
             and a newer run doesn't replace that. Start run 7 again, or ask a person if it can't pass.",
        ),
        (
            Flaw::OpenAiRemark(RemarkId("r1".into())),
            "A comment of an AI is open. Fix it, or reject it with a reason.",
        ),
    ];

    for (flaw, text) in cases {
        assert_eq!(flaw.to_string(), text);
    }
}
