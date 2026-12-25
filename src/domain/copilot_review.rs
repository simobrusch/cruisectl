//! What became of a review by Copilot. One that it couldn't do looks nearly like one
//! that found nothing.

use super::{Gap, Pr, Verdict, is_copilot};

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
        let all = self.reviewers.iter();
        let mut of_copilot = all.filter(|review| {
            let is_waiting = review.verdict == Verdict::Waiting;
            // GitHub marks what Copilot has written, but not a request.
            let is_sure = is_waiting || review.ai.is_some();
            is_sure && !review.is_team && is_copilot(&review.person.name)
        });
        if of_copilot
            .clone()
            .any(|review| review.verdict == Verdict::Waiting)
        {
            return CopilotReview::Waiting;
        }
        if !self.is_read_whole() {
            return CopilotReview::NotRead;
        }
        let Some(review) = of_copilot.next_back() else {
            return CopilotReview::None;
        };
        let is_outdated = |gap: &Gap| matches!(gap, Gap::AiReviewOutdated(who) if is_copilot(who));
        let gaps = self.clean.gaps();
        if review.commit.as_ref() != Some(&self.head) || gaps.iter().any(is_outdated) {
            return CopilotReview::Old;
        }
        let told = gaps.iter().find_map(|gap| match gap {
            Gap::AiReviewUnclear { who, says } if is_copilot(who) => Some(says),
            _ => None,
        });
        // GitHub tells the effort of a real one. Of an approval, it isn't read.
        let may_lack = review.verdict == Verdict::Approved;
        let ai = review.ai.as_ref();
        let without_effort = ai.filter(|ai| ai.effort.is_none() && !may_lack);
        let doubt = told.or(without_effort.map(|ai| &ai.first_line));
        match doubt {
            Some(says) if is_refusal(says) => CopilotReview::Refused(says.clone()),
            Some(says) => CopilotReview::Unclear(says.clone()),
            None => CopilotReview::Finished,
        }
    }
}

/// Whether a review that begins like this says that Copilot couldn't look.
pub(super) fn is_refusal(says: &str) -> bool {
    let says = says.trim().to_lowercase().replace('\u{2019}', "'");
    REFUSALS.iter().any(|refusal| says.starts_with(refusal))
}

#[cfg(test)]
mod tests;
