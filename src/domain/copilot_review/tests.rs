//! What a pull request tells about the review by Copilot.

use super::*;
use crate::domain::fixtures::{lena, pr, review};
use crate::domain::{AiReview, Cleanliness, Gap, Person, Review, Sha, Verdict};

fn by(name: &str) -> Review {
    let person = Person {
        name: name.into(),
        ..lena()
    };
    Review {
        verdict: Verdict::Commented,
        commit: Some(pr(1).head),
        ai: Some(AiReview {
            effort: Some("balanced".into()),
            first_line: String::new(),
        }),
        ..review(person, 3)
    }
}

fn of(reviewers: Vec<Review>, gaps: Vec<Gap>) -> CopilotReview {
    let clean = if gaps.is_empty() {
        Cleanliness::Clean(pr(1).head)
    } else {
        Cleanliness::Unknown(gaps)
    };
    let pr = Pr {
        reviewers,
        remarks: Some(Vec::new()),
        clean,
        ..pr(1)
    };
    pr.copilot_review()
}

#[test]
fn only_copilot_itself_counts_as_copilot() {
    assert_eq!(of(vec![by("Copilot")], vec![]), CopilotReview::Finished);

    let team = Review {
        is_team: true,
        ..by("Copilot")
    };
    // GitHub marks the reviews of Copilot, and this one has no mark.
    let person = Review {
        ai: None,
        ..by("Copilot")
    };
    for other in [by("copilot-fan"), by("Lena"), team, person] {
        let about = format!("{other:?}");
        assert_eq!(of(vec![other], vec![]), CopilotReview::None, "{about}");
    }
}

/// What another AI said says nothing about Copilot.
#[test]
fn a_gap_of_another_ai_is_none_of_copilot() {
    let unclear = |who: &str| Gap::AiReviewUnclear {
        who: who.into(),
        says: "Hello.".into(),
    };
    let both = || vec![by("other-bot"), by("Copilot")];

    let told = of(both(), vec![unclear("other-bot")]);
    assert_eq!(told, CopilotReview::Finished);
    let told = of(both(), vec![Gap::AiReviewOutdated("other-bot".into())]);
    assert_eq!(told, CopilotReview::Finished);
    let told = of(both(), vec![unclear("Copilot")]);
    assert_eq!(told, CopilotReview::Unclear("Hello.".into()));
}

#[test]
fn a_review_that_may_be_hidden_is_not_missing() {
    let unread = Gap::SourceFailed("reviews".into());
    assert_eq!(of(vec![], vec![unread.clone()]), CopilotReview::NotRead);
    assert_eq!(
        of(vec![by("Copilot")], vec![unread]),
        CopilotReview::NotRead
    );

    let without_remarks = Pr {
        remarks: None,
        clean: Cleanliness::Clean(pr(1).head),
        ..pr(1)
    };
    assert_eq!(without_remarks.copilot_review(), CopilotReview::NotRead);
}

/// A check that waits for somebody hides nothing about the review.
#[test]
fn other_gaps_change_nothing() {
    let other = Gap::StillRunning("Test".into());
    assert_eq!(
        of(vec![by("Copilot")], vec![other]),
        CopilotReview::Finished
    );
}

#[test]
fn a_review_of_an_older_commit_is_old() {
    for commit in [Some(Sha("a0".into())), None] {
        let old = Review {
            commit,
            ..by("Copilot")
        };
        assert_eq!(of(vec![old], vec![]), CopilotReview::Old);
    }
}

/// The request is newer than the review that is there.
#[test]
fn a_review_that_was_asked_for_again_is_not_finished() {
    let asked = Review {
        verdict: Verdict::Waiting,
        ai: None,
        ..by("Copilot")
    };
    assert_eq!(
        of(vec![by("Copilot"), asked], vec![]),
        CopilotReview::Waiting
    );
}
