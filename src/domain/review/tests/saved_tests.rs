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

/// Answers of the user are saved under this ID.
#[test]
fn the_id_of_a_finding_never_changes() {
    let two_lines = found(vec![finding(2, LEAK), finding(4, LEAK)]);
    let ids = |answer: &Value| -> Vec<String> {
        let review = Case::new().review(answer);
        review.findings.into_iter().map(|one| one.id.0).collect()
    };

    let one = "ac68b715b2bbc964225a5783bef200e3c1a9493d3473d2641d926edcbb8b5170";
    assert_eq!(ids(&found(vec![finding(2, LEAK)])), [one]);
    let two = [
        "4e713fa856a8b4344d7fd9af9aa0da1e9a01bee09d570090cc5167cdfa8c8d17",
        "8acf262b35627350107190d886b753cad48c920b2fcb30f2acb0a012e5e275cf",
    ];
    assert_eq!(ids(&two_lines), two);
}
