//! A review of a commit that changes one file and has two criteria. It found
//! nothing. Each test changes one thing about it.

mod carry_tests;
mod count_tests;
mod place_tests;
mod read_tests;
mod saved_tests;

use serde_json::{Value, json};

use super::*;
use crate::domain::proof::{Answer, Target};
use crate::domain::weakened::Text;

const PAY: &str = "src/pay.rs";
const CODE: &str = "fn pay() {\n    take(visa);\n    done();\n    take(visa);\n}\n";
const LEAK: &str = "The card number gets into the log.";

struct Case {
    commit: Sha,
    criteria: Vec<String>,
    has_description: bool,
    changes: Vec<FilePair>,
    earlier: Vec<AiFinding>,
}

impl Case {
    fn new() -> Self {
        Self {
            commit: Sha("a1b2c3".into()),
            criteria: vec!["Visa works".into(), "Amex is refused".into()],
            has_description: true,
            changes: vec![file(PAY, Some(Text::Whole(CODE.into())))],
            earlier: Vec::new(),
        }
    }

    /// The review after this one, of the next commit, with this file.
    fn after(review: &ReviewAnswer, code: &str) -> Self {
        Self {
            commit: Sha(format!("{}+", review.commit.0)),
            changes: vec![file(PAY, Some(Text::Whole(code.into())))],
            earlier: review.findings.clone(),
            ..Self::new()
        }
    }

    fn read(&self, answer: &Value) -> Result<ReviewAnswer, NoReview> {
        let asked = Asked {
            commit: &self.commit,
            criteria: &self.criteria,
            has_description: self.has_description,
            changes: &self.changes,
            earlier: &self.earlier,
        };
        read_review(answer, &asked)
    }

    fn review(&self, answer: &Value) -> ReviewAnswer {
        self.read(answer).expect("a review")
    }
}

fn file(path: &str, now: Option<Text>) -> FilePair {
    FilePair {
        path: path.into(),
        old_path: None,
        was: None,
        now,
    }
}

fn nothing_found() -> Value {
    json!({
        "criteria": [
            {
                "number": 1,
                "answer": "met",
                "words": "It takes the card.",
                "proof": {"kind": "test", "path": "tests/pay.rs", "line": null, "name": "takes_visa"},
            },
            {
                "number": 2,
                "answer": "met",
                "words": null,
                "proof": {"kind": "change", "path": PAY, "line": 3, "name": null},
            },
        ],
        "description": "fits",
        "findings": [],
        "earlier": [],
        "checked": ["Every path that takes a card"],
    })
}

/// The answer with one part replaced, such as `/criteria/0/answer`.
fn with(place: &str, value: Value) -> Value {
    changed(nothing_found(), place, value)
}

fn changed(mut answer: Value, place: &str, value: Value) -> Value {
    *answer.pointer_mut(place).expect("this part") = value;
    answer
}

fn finding(line: impl Into<Value>, words: &str) -> Value {
    json!({
        "about": "code",
        "criterion": null,
        "path": PAY,
        "line": line.into(),
        "words": words,
        "weight": "high",
    })
}

fn found(findings: Vec<Value>) -> Value {
    with("/findings", findings.into())
}

/// The reviewer says this about the first earlier finding.
fn earlier(now: &str) -> Value {
    let one = json!({"number": 1, "now": now, "line": null, "words": null});
    with("/earlier", json!([one]))
}

fn said(text: &str) -> Said {
    Said::of(text).expect("words")
}

fn words(review: &ReviewAnswer) -> Vec<&str> {
    let words = review.findings.iter().map(|one| one.words.as_str());
    words.collect()
}
