//! The saved form, which newer versions have to read.

use super::*;

/// If this fails, reviews that are saved already can't be read any more. Then
/// read the old form too instead of changing the text here.
#[test]
fn saved_reviews_stay_readable() {
    let saved = include_str!("saved_review.json");

    let review: ReviewAnswer = serde_json::from_str(saved).expect("readable");

    assert_eq!(review, sample());
    let text = serde_json::to_string_pretty(&review).expect("JSON");
    assert_eq!(text, saved.trim_end());
}

/// Has every variant.
fn sample() -> ReviewAnswer {
    let commit = Sha("a1b2c3".into());
    let criterion = CriterionId("visa".into());
    let words = |text: &str| Said::of(text).expect("words");
    let place = |line, found| {
        Some(Place {
            path: PAY.into(),
            line,
            found,
        })
    };
    let reason = || words("The log is only for tests.");
    let rejected = |reply| FindingState::Rejected {
        reason: reason(),
        reply,
    };
    let code = About::Code;
    let gone = |fixed| FindingState::Gone { fixed };
    let findings = [
        (code, place(Some(2), Found::Yes), FindingState::Open),
        (
            About::NotDone,
            place(None, Found::NoFile),
            FindingState::Fixed(commit.clone()),
        ),
        (
            About::NotDescribed,
            place(Some(9), Found::NoLine),
            rejected(Reply::NotYet),
        ),
        (code, place(Some(9), Found::Unread), rejected(Reply::No)),
        (code, None, rejected(Reply::Agrees)),
        (code, None, gone(Some(commit.clone()))),
        (code, None, gone(None)),
    ];
    let findings = findings.into_iter().zip(1..);
    let findings: Vec<_> = findings
        .map(|((about, place, state), number)| AiFinding {
            id: FindingId(format!("f{number}")),
            about,
            criterion: (number == 1).then(|| criterion.clone()),
            place,
            words: words(LEAK),
            weight: if number == 1 {
                Weight::High
            } else {
                Weight::Low
            },
            state,
            decision: match number {
                1 => Some(Decision::Wants),
                2 => Some(Decision::Rejects(reason())),
                _ => None,
            },
            seen: commit.clone(),
            more: (number == 1).then(|| words("Still there.")),
        })
        .collect();
    ReviewAnswer {
        criteria: vec![CriterionAnswer {
            proposal: Proposal {
                criterion,
                commit: commit.clone(),
                answer: Answer::Met,
                target: None,
                dispute: None,
            },
            words: Some(words("It takes the card.")),
        }],
        description: Some(Described::Differs),
        findings,
        checked: vec![words("Every path that takes a card")],
        left_out: LeftOut {
            high: 1,
            low: 2,
            checked: 3,
        },
        commit,
    }
}

/// Answers of the user are saved under these IDs.
#[test]
fn the_id_of_a_finding_never_changes() {
    let ids = [
        (
            json!(2),
            "ac9f92da25d801325effc4aaaaf64bf9b5532c1d1bc44fab7bdcd3e2ce802cc3",
        ),
        (
            json!(4),
            "18d583d9a944090cf4c1f5ded9eda28854a53cf051ea417ed8d85bddcdfb34b2",
        ),
        (
            json!(3),
            "195fcb44cfb38c82bc8a5b9e29c4a79d37631360563c7b6ac9d18025cf61b4a7",
        ),
        (
            json!(9),
            "19d6bf4a6871b3c828e33d0360a1d0fb947391ee86eea3cc4ea914f286750f91",
        ),
        (
            json!(null),
            "8fef2b1b0a29ab8b7462cac2cbb5ea266427e9098637ddcf6deef145310097ce",
        ),
    ];
    for (line, id) in ids {
        let review = Case::new().review(&found(vec![finding(line.clone(), LEAK)]));
        assert_eq!(review.findings[0].id.0, id, "{line}");
    }
}
