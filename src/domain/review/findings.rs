//! Reads what the reviewer answered.

use serde_json::{Value, json};

use super::{Asked, ReviewAnswer};

/// Why an answer is no review. Ask once more, and then the user.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum NoReview {
    #[error("the reviewer gave no answer in the form that it was asked for")]
    Form,
    #[error("the reviewer didn't say what it checked")]
    NothingChecked,
    #[error("the reviewer left out a criterion")]
    CriterionLeftOut,
    #[error("the reviewer named a criterion that the story doesn't have")]
    UnknownCriterion,
    #[error("the reviewer named an earlier finding that doesn't exist")]
    UnknownFinding,
    #[error("the reviewer objects to something, but doesn't say what")]
    NoWords,
    #[error("the reviewer didn't compare the description of the pull request with the change")]
    DescriptionLeftOut,
}

/// The form of the answer, as a JSON Schema.
pub fn shape() -> Value {
    json!({})
}

pub fn read_review(_answer: &Value, _asked: &Asked) -> Result<ReviewAnswer, NoReview> {
    Err(NoReview::Form)
}
