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

/// An AI can say nothing at all, and that is no name.
#[test]
fn a_review_without_words_is_not_quoted() {
    for says in ["", " \u{200b}\n"] {
        let gap = Gap::AiReviewUnclear {
            who: "x".into(),
            says: says.into(),
        };
        assert_eq!(
            gap.to_string(),
            "Nothing proves that \"x\" has really reviewed this. Ask for a new review."
        );
    }
}

/// Asking again doesn't help without quota, and nothing is unclear about it.
#[test]
fn a_review_that_copilot_could_not_do_is_told_as_such() {
    let gap = |says: &str| Gap::AiReviewUnclear {
        who: "copilot".into(),
        says: says.into(),
    };
    for says in [
        "Copilot was unable to review this pull request because you have no quota.",
        "Copilot wasn't able to review any files in this pull request.",
        "Copilot wasn\u{2019}t able to review any files in this pull request.",
    ] {
        assert_eq!(gap(says).short(), "AI couldn't review");
        assert_eq!(
            gap(says).to_string(),
            format!(
                "\"copilot\" couldn't review this. It says: \"{says}\". Without its \
                 review, this doesn't become clean. You can still review and merge it yourself."
            )
        );
        assert_eq!(gap(says).next_step(), NextStep::AskPerson);
    }
    // These words can be about anything.
    let other = gap("Fine, but Copilot was unable to review one file.");
    assert_eq!(other.short(), "AI review unclear");
}

#[test]
fn a_card_has_the_answer_with_its_first_reason() {
    let failed = || Flaw::CheckFailed("lint".into());
    let not_clean = |flaws: &[Flaw]| Cleanliness::NotClean {
        flaws: flaws.to_vec(),
        gaps: vec![Gap::NotReadYet],
    };
    let clean = Cleanliness::Clean(Sha("c01".into()));
    for (answer, text) in [
        (clean, "clean"),
        (not_clean(&[failed()]), "not clean: checks failed"),
        (
            not_clean(&[Flaw::Conflict, failed()]),
            "not clean: conflicts",
        ),
        (
            Cleanliness::Unknown(vec![Gap::RequiredUnknown, Gap::MergeStatePending]),
            "not proven: required checks unknown",
        ),
        // Neither of them should happen, and then nothing is claimed.
        (not_clean(&[]), "not clean"),
        (Cleanliness::Unknown(Vec::new()), "not proven"),
    ] {
        assert_eq!(answer.short(), text);
    }
}

/// So that it is clear what happened, also on a narrow card.
#[test]
fn every_reason_has_a_short_text_of_its_own() {
    let mut texts: Vec<_> = gaps_with_texts()
        .iter()
        .map(|(gap, _, _)| gap.short())
        .collect();
    for text in &texts {
        assert!((5..=26).contains(&text.len()), "{text}");
    }
    let all = texts.len();
    texts.sort_unstable();
    texts.dedup();
    assert_eq!(texts.len(), all);
}
