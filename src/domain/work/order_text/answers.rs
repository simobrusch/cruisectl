//! What the agent says about the comments that it was told about.

use serde_json::Value;

use super::Asked;
use crate::domain::Sha;
use crate::domain::review::AiFinding;
use crate::domain::work::{Answer, Rejection};

/// Why the answers can't be used. The reasons fit after "because".
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum NoAnswers {
    #[error("the agent didn't answer the comments in the form that it was asked for")]
    Form,
    #[error("the agent answered a comment that it wasn't told about")]
    UnknownNumber,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FixAnswers {
    /// What counts for the work. A comment that isn't here stays open.
    pub answers: Vec<Answer>,
    /// The agent rejects these, but the user wants them. They stay open, and the
    /// user can read why.
    pub against_user: Vec<Rejection>,
}

/// The part `answers` of the answer, as a JSON Schema.
pub fn answers_shape() -> Value {
    Value::Null
}

/// What the agent says about the comments that it was asked about.
pub fn read_answers(_answer: &Value, _asked: &[Asked]) -> Result<FixAnswers, NoAnswers> {
    Ok(FixAnswers::default())
}

/// The findings with what the writer says about them.
pub fn settle(findings: &[AiFinding], _answers: &FixAnswers, _fix: Option<&Sha>) -> Vec<AiFinding> {
    findings.to_vec()
}
