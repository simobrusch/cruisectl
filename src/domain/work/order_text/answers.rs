//! What the agent says about the comments that it was told about.

use std::fmt;

use serde::de::Error;
use serde::{Deserialize, Deserializer};
use serde_json::{Number, Value, json};

use super::is_small;
use crate::domain::Sha;
use crate::domain::review::{AiFinding, Decision, FindingState, Reply, Said};
use crate::domain::work::{Answer, Open, Rejection, Settled};

/// Why the answers can't be used. The reasons fit after "because". What the agent
/// did to the files is not lost: ask it again in the same conversation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum NoAnswers {
    #[error("the agent didn't answer the comments in the form that it was asked for")]
    Form,
    #[error("the agent answered a comment that it wasn't told about")]
    UnknownNumber,
}

#[derive(Clone, Default, PartialEq, Eq)]
pub struct FixAnswers {
    /// What counts for the work. A comment that isn't here stays open.
    pub answers: Vec<Answer>,
    /// The agent rejects these, but the user wants them. They stay open, and the
    /// user can read why.
    pub against_user: Vec<Rejection>,
}

/// Without the reasons, which are words of an agent.
impl fmt::Debug for FixAnswers {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FixAnswers")
            .field("answers", &self.answers.len())
            .field("against_user", &self.against_user.len())
            .finish_non_exhaustive()
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawAnswer {
    #[serde(deserialize_with = "whole_number")]
    number: u64,
    how: RawHow,
    reason: Option<String>,
}

/// An integer can be written as 1.0 too, and the form allows that.
fn whole_number<'de, D: Deserializer<'de>>(from: D) -> Result<u64, D::Error> {
    let number = Number::deserialize(from)?;
    let whole = || number.to_string().strip_suffix(".0")?.parse().ok();
    let whole = number.as_u64().or_else(whole);
    whole.ok_or_else(|| D::Error::custom("no whole number"))
}

#[derive(Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum RawHow {
    Fixed,
    Rejected,
}

/// The part `answers` of the answer, as a JSON Schema. The task of the order says
/// what it means.
pub fn answers_shape() -> Value {
    json!({
        "type": "array",
        "items": {
            "type": "object",
            "properties": {
                "number": { "type": "integer" },
                "how": { "type": "string", "enum": ["fixed", "rejected"] },
                "reason": { "type": ["string", "null"] },
            },
            "required": ["how", "number", "reason"],
            "additionalProperties": false,
        },
    })
}

/// What the agent says about the comments that it was asked about, in their
/// order.
///
/// One with no answer, with two that contradict each other, or rejected without a
/// reason isn't in it. A number that no comment has makes all of them unusable:
/// who counts in another way means other comments.
///
/// `findings` are those of the newest review with what the user has decided by
/// now, which can be more than when the order was written.
pub fn read_answers(
    answer: &Value,
    asked: &[Open],
    findings: &[AiFinding],
) -> Result<FixAnswers, NoAnswers> {
    let all = answer.get("answers").and_then(Value::as_array);
    let all = all.ok_or(NoAnswers::Form)?;
    // A list would be read as the parts of an answer in their order.
    if !all.iter().all(Value::is_object) {
        return Err(NoAnswers::Form);
    }
    let all: Result<Vec<RawAnswer>, _> = all.iter().map(RawAnswer::deserialize).collect();
    let all = all.map_err(|_| NoAnswers::Form)?;
    let count = asked.len() as u64;
    if all.iter().any(|one| one.number == 0 || one.number > count) {
        return Err(NoAnswers::UnknownNumber);
    }
    let mut read = FixAnswers::default();
    for (number, asked) in (1..).zip(asked) {
        let about: Vec<&RawAnswer> = all.iter().filter(|one| one.number == number).collect();
        let point = asked.clone();
        match settled(&about) {
            Some(Settled::Rejected(reason)) => match is_wanted(asked, findings) {
                Some(true) => read.against_user.push(Rejection { point, reason }),
                Some(false) => {
                    let how = Settled::Rejected(reason);
                    read.answers.push(Answer { point, how });
                }
                None => {}
            },
            Some(how) => read.answers.push(Answer { point, how }),
            None => {}
        }
    }
    Ok(read)
}

/// Whether the user has decided that it has to be fixed. `None` if nobody knows
/// the finding any more, so nobody can tell.
fn is_wanted(point: &Open, findings: &[AiFinding]) -> Option<bool> {
    let Open::Finding(id) = point else {
        return Some(false);
    };
    let finding = findings.iter().find(|one| one.id == *id)?;
    Some(finding.decision == Some(Decision::Wants))
}

/// What all answers to one comment say together.
fn settled(about: &[&RawAnswer]) -> Option<Settled> {
    let how = about.first()?.how;
    if about.iter().any(|one| one.how != how) {
        return None;
    }
    if how == RawHow::Fixed {
        return Some(Settled::Fixed);
    }
    let reasons = about.iter().filter_map(|one| one.reason.as_deref());
    let reasons = reasons.filter(|reason| !is_placeholder(reason));
    let reasons = reasons.collect::<Vec<_>>().join(" ");
    let reason = Said::of(&reasons)?;
    Some(Settled::Rejected(reason.as_str().to_owned()))
}

/// What AIs write where they have nothing to say.
fn is_placeholder(reason: &str) -> bool {
    const PLACEHOLDERS: [&str; 7] = [
        "na",
        "nil",
        "none",
        "noreason",
        "notapplicable",
        "null",
        "undefined",
    ];
    let letters = reason.chars().filter(|sign| sign.is_alphanumeric());
    let letters = letters.collect::<String>().to_lowercase();
    PLACEHOLDERS.contains(&letters.as_str())
}

/// The findings with what the writer says about them. `fix` is the commit that
/// the fix became, and `None` if it changed no file or isn't committed yet.
///
/// Only `state` changes, never what the user has decided. A finding that the user
/// wants can't be rejected: it would stay open for ever, since a review says of a
/// rejected one only who is right, and never that it is gone. Nothing has to be
/// done about the others once the writer has rejected them, so a second answer
/// changes nothing. That makes it safe to call this when the agent has ended, and
/// once more with the commit.
pub fn settle_findings(
    findings: &[AiFinding],
    answers: &FixAnswers,
    fix: Option<&Sha>,
) -> Vec<AiFinding> {
    let state = |finding: &AiFinding| {
        if !finding.starts_round() && !is_small(finding) {
            return None;
        }
        let is_it = |point: &Open| matches!(point, Open::Finding(id) if *id == finding.id);
        let against = answers.against_user.iter().find(|one| is_it(&one.point));
        let answer = answers.answers.iter().find(|one| is_it(&one.point));
        let reason = match (against, answer.map(|one| &one.how)) {
            (Some(rejection), _) => &rejection.reason,
            (None, Some(Settled::Rejected(reason))) => reason,
            (None, Some(Settled::Fixed)) => {
                // In the commit that the review saw, it wasn't fixed.
                let fix = fix.filter(|fix| **fix != finding.seen)?;
                return Some(FindingState::Fixed(fix.clone()));
            }
            (None, None) => return None,
        };
        if finding.decision == Some(Decision::Wants) {
            return None;
        }
        let reason = Said::of(reason)?;
        let reply = Reply::NotYet;
        Some(FindingState::Rejected { reason, reply })
    };
    let settled = |finding: &AiFinding| AiFinding {
        state: state(finding).unwrap_or_else(|| finding.state.clone()),
        ..finding.clone()
    };
    findings.iter().map(settled).collect()
}
