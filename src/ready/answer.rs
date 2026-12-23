//! What an AI said about a story. It may say anything, so only an answer
//! without any doubt makes a story ready.

use serde::Deserialize;
use serde_json::Value;

use crate::clean::clean;
use crate::domain::{Readiness, ReadyAnswer};

pub(super) const READY: &str = "ready";
pub(super) const UNCLEAR: &str = "unclear";
pub(super) const TOO_BIG: &str = "too big";

pub(super) const QUESTIONS: usize = 5;
pub(super) const PARTS: usize = 8;

/// In characters.
const LONGEST_REASON: usize = 500;
const LONGEST_QUESTION: usize = 300;
const LONGEST_PART: usize = 80;

const STILL_ASKS: &str = "The AI called it ready, but still has questions.";
const HAS_REMARK: &str = "The AI called it ready, but not without a remark.";
const HAS_PARTS: &str = "The AI called it ready, but named several parts.";
const ONLY_QUESTIONS: &str = "The questions have to be answered first.";
const NO_SPLIT: &str = "The AI didn't say why. Read the story yourself, or check it again.";

/// It doesn't tell what the answer was, because that may be confidential.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("The AI's answer about the story can't be used. Check the story again.")]
pub struct BadAnswer;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Said {
    readiness: String,
    reason: String,
    parts: Vec<String>,
    questions: Vec<String>,
}

/// Any text in the result is in one line and safe to show. A word that we don't
/// know becomes `Unknown`. An unclear story without a reason or a question helps
/// nobody, so that is a bad answer.
pub fn read_answer(answer: &Value) -> Result<ReadyAnswer, BadAnswer> {
    // A list would also be read as the fields in their order.
    if !answer.is_object() {
        return Err(BadAnswer);
    }
    let said = Said::deserialize(answer).map_err(|_| BadAnswer)?;
    let questions = lines(&said.questions, QUESTIONS, LONGEST_QUESTION);
    let parts = lines(&said.parts, PARTS, LONGEST_PART);
    let reason = line(&said.reason, LONGEST_REASON);
    let readiness = match said.readiness.as_str() {
        READY => called_ready(reason.as_deref(), &parts, &questions),
        TOO_BIG => {
            let reason = reason.unwrap_or_else(|| NO_SPLIT.into());
            Readiness::TooBig(with_parts(reason, &parts))
        }
        UNCLEAR if reason.is_none() && questions.is_empty() => return Err(BadAnswer),
        UNCLEAR => Readiness::Unclear(reason.unwrap_or_else(|| ONLY_QUESTIONS.into())),
        _ => Readiness::Unknown,
    };
    Ok(ReadyAnswer {
        readiness,
        questions,
    })
}

/// Several parts are several pull requests, and a question or a remark is a
/// doubt, whatever the word is.
fn called_ready(reason: Option<&str>, parts: &[String], questions: &[String]) -> Readiness {
    let remark = reason.map(|text| format!(" It said: {text}"));
    let remark = remark.unwrap_or_default();
    let with_remark = |text: &str| format!("{text}{remark}");
    if parts.len() > 1 {
        Readiness::TooBig(with_parts(with_remark(HAS_PARTS), parts))
    } else if !questions.is_empty() {
        Readiness::Unclear(with_remark(STILL_ASKS))
    } else if reason.is_some() {
        Readiness::Unclear(with_remark(HAS_REMARK))
    } else {
        Readiness::Ready
    }
}

fn with_parts(reason: String, parts: &[String]) -> String {
    if parts.is_empty() {
        return reason;
    }
    format!("{reason} Parts: {}", parts.join("; "))
}

/// The first ones with anything to see in them.
fn lines(texts: &[String], most: usize, longest: usize) -> Vec<String> {
    let texts = texts.iter().filter_map(|text| line(text, longest));
    texts.take(most).collect()
}

fn line(text: &str, longest: usize) -> Option<String> {
    let text = clean(text);
    let text = text.trim();
    if text.chars().all(is_invisible) {
        return None;
    }
    if text.chars().count() > longest {
        return Some(text.chars().take(longest - 1).chain(['…']).collect());
    }
    Some(text.into())
}

/// White space, and what [`clean`] keeps because it is a part of other signs.
fn is_invisible(c: char) -> bool {
    c.is_whitespace()
        || matches!(
            c,
            '\u{34f}'
                | '\u{17b4}'
                | '\u{17b5}'
                | '\u{180b}'..='\u{180f}'
                | '\u{200c}'
                | '\u{200d}'
                | '\u{2800}'
                | '\u{fe00}'..='\u{fe0f}'
                | '\u{e0100}'..='\u{e01ef}'
        )
}
