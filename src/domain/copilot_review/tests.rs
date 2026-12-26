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
    let told = of(both(), vec![Gap::AiReviewPending("other-bot".into())]);
    assert_eq!(told, CopilotReview::Finished);
    let told = of(both(), vec![unclear("Copilot")]);
    assert_eq!(told, CopilotReview::Unclear("Hello.".into()));
}

#[test]
fn a_review_that_may_be_hidden_is_not_missing() {
    for unread in [
        Gap::NotReadYet,
        Gap::SourceFailed("reviews".into()),
        Gap::MoreThanWeRead("reviews".into()),
        Gap::SourceFailed("all reviewers".into()),
        Gap::SourceFailed("all of the pull request".into()),
    ] {
        let told = |reviews| of(reviews, vec![unread.clone()]);
        assert_eq!(told(vec![]), CopilotReview::NotRead, "{unread:?}");
        assert_eq!(told(vec![by("Copilot")]), CopilotReview::NotRead);
    }

    let without_remarks = Pr {
        remarks: None,
        clean: Cleanliness::Clean(pr(1).head),
        ..pr(1)
    };
    assert_eq!(without_remarks.copilot_review(), CopilotReview::NotRead);
}

/// Many of these stay, such as a missing right, and nobody would ever ask Copilot.
#[test]
fn other_gaps_change_nothing() {
    for other in [
        Gap::StillRunning("Test".into()),
        Gap::ChecksNotReadable,
        Gap::SourceFailed("the checks".into()),
        Gap::SourceFailed("the rules of main".into()),
        Gap::SourceFailed("changed files".into()),
        Gap::SourceFailed("workflow runs".into()),
        // It can't be Copilot.
        Gap::SourceFailed("the name of a team".into()),
        // The short list, which has only opinions.
        Gap::SourceFailed("all reviews".into()),
        Gap::MoreThanWeRead("checks".into()),
        Gap::MoreThanWeRead("comments".into()),
    ] {
        let told = |reviews| of(reviews, vec![other.clone()]);
        assert_eq!(
            told(vec![by("Copilot")]),
            CopilotReview::Finished,
            "{other:?}"
        );
        assert_eq!(told(vec![]), CopilotReview::None, "{other:?}");
    }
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

/// GitHub names an effort whenever Copilot has looked.
#[test]
fn a_review_without_an_effort_proves_nothing() {
    let without = |first_line: &str| Review {
        ai: Some(AiReview {
            effort: None,
            first_line: first_line.into(),
        }),
        ..by("Copilot")
    };
    let unclear = CopilotReview::Unclear("Hello.".into());
    assert_eq!(of(vec![without("Hello.")], vec![]), unclear);

    let unable = "Copilot was unable to review this pull request.";
    let refused = CopilotReview::Refused(unable.into());
    assert_eq!(of(vec![without(unable)], vec![]), refused);
}

/// The request is newer than the review that is there, and known from the short list.
#[test]
fn a_review_that_was_asked_for_again_is_not_finished() {
    let asked = || Review {
        verdict: Verdict::Waiting,
        ai: None,
        ..by("Copilot")
    };
    let pending = Gap::AiReviewPending("Copilot".into());
    for gaps in [
        vec![pending.clone()],
        vec![Gap::NotReadYet, pending.clone()],
        vec![Gap::SourceFailed("reviews".into()), pending],
    ] {
        assert_eq!(of(vec![asked()], gaps), CopilotReview::Waiting);
    }
    // GitHub says that it is a person.
    assert_eq!(of(vec![asked()], vec![]), CopilotReview::None);
}
