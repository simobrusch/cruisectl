//! What became of a review by Copilot. One that it couldn't do looks nearly like one
//! that found nothing.

use super::{Gap, Pr, is_copilot};

/// How a gap calls the reviews, if some couldn't be read.
pub const UNREAD_REVIEWS: &str = "reviews";
/// The same for everybody who was asked for one.
pub const UNREAD_REVIEWERS: &str = "all reviewers";
/// The same for something that GitHub didn't name.
pub const UNREAD_PR: &str = "all of the pull request";

/// How Copilot begins if it couldn't look, such as without quota or if it can read none
/// of the files.
const REFUSALS: [&str; 2] = [
    "copilot was unable to review",
    "copilot wasn't able to review",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CopilotReview {
    /// Not all of the pull request could be read, so there may be one.
    NotRead,
    None,
    /// It was asked and hasn't answered yet.
    Waiting,
    /// It has looked at the newest commit.
    Finished,
    /// It has only looked at an older commit.
    Old,
    /// It couldn't look at the newest commit. Why, in its own words.
    Refused(String),
    /// Nothing proves that it has looked. What it says begins like this.
    Unclear(String),
}

impl Pr {
    /// What became of the newest review by Copilot. A colleague with a similar name is
    /// somebody else.
    pub fn copilot_review(&self) -> CopilotReview {
        let gaps = self.clean.gaps();
        // GitHub doesn't mark a request, but it says whether a person was asked.
        let is_asked = |gap: &Gap| matches!(gap, Gap::AiReviewPending(who) if is_copilot(who));
        if gaps.iter().any(is_asked) {
            return CopilotReview::Waiting;
        }
        if self.remarks.is_none() || gaps.iter().any(can_hide_reviews) {
            return CopilotReview::NotRead;
        }
        let mut reviews = self.reviewers.iter();
        let found = reviews.find_map(|review| {
            let is_its = !review.is_team && is_copilot(&review.person.name);
            Some((review, review.ai.as_ref().filter(|_| is_its)?))
        });
        let Some((review, ai)) = found else {
            return CopilotReview::None;
        };
        if review.commit.as_ref() != Some(&self.head) {
            return CopilotReview::Old;
        }
        let told = gaps.iter().find_map(|gap| match gap {
            Gap::AiReviewUnclear { who, says } if is_copilot(who) => Some(says),
            _ => None,
        });
        // GitHub tells the effort of a real one.
        let without_effort = ai.effort.is_none().then_some(&ai.first_line);
        match told.or(without_effort) {
            Some(says) if is_refusal(says) => CopilotReview::Refused(says.clone()),
            Some(says) => CopilotReview::Unclear(says.clone()),
            None => CopilotReview::Finished,
        }
    }
}

/// Whether there may be a review or a request that nobody has seen. Other gaps can stay
/// for good, such as a missing right to read the checks, and then nobody would ever ask
/// Copilot.
fn can_hide_reviews(gap: &Gap) -> bool {
    match gap {
        Gap::NotReadYet => true,
        Gap::SourceFailed(what) | Gap::MoreThanWeRead(what) => {
            [UNREAD_REVIEWS, UNREAD_REVIEWERS, UNREAD_PR].contains(&what.as_str())
        }
        _ => false,
    }
}

/// Whether a review that begins like this says that Copilot couldn't look.
pub(super) fn is_refusal(says: &str) -> bool {
    let says = says.trim().to_lowercase().replace('\u{2019}', "'");
    REFUSALS.iter().any(|refusal| says.starts_with(refusal))
}

#[cfg(test)]
mod tests;
