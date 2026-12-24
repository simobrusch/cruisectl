//! The recorded lines are written by hand from Claude Code's documentation.

mod command;
mod endings;
mod events;
mod faults;
mod hostile;
mod prices;

use std::time::Duration;

use jiff::Timestamp;
use serde_json::{Value, json};

use super::Claude;
use crate::agent::lines::Lines;
use crate::agent::program::Program as _;
use crate::agent::samples::{CONVERSATION, job};
use crate::agent::{AgentEnd, Rights, Sign, StepJob};
use crate::domain::work::{Conversation, Need, Step, StepEnd};

const NOW: Timestamp = Timestamp::constant(1_798_030_000, 0);
/// What we measured, which isn't what the lines say.
const TOOK: Duration = Duration::from_millis(95_900);
const BUILD: &str = include_str!("lines/build.jsonl");
const PLAN: &str = include_str!("lines/plan.jsonl");

fn reader() -> StepJob {
    StepJob {
        rights: Rights::Read,
        shape: Some(json!({"type": "object"})),
        ..job()
    }
}

fn going_on() -> StepJob {
    StepJob {
        conversation: Conversation {
            id: CONVERSATION,
            is_started: true,
        },
        ..job()
    }
}

/// Reads the output and returns all signs, and the end with this exit code.
fn read(job: &StepJob, output: &[u8], code: Option<i32>) -> (Vec<Sign>, AgentEnd) {
    let mut claude = Claude {
        now: || NOW,
        ..Claude::new(job)
    };
    let mut lines = Lines::default();
    let mut signs = Vec::new();
    for part in output.chunks(1000) {
        let found = lines.take(part);
        signs.extend(found.iter().flat_map(|line| claude.read(line)));
    }
    signs.extend(lines.last().iter().flat_map(|line| claude.read(line)));
    (signs, claude.end(code, TOOK))
}

fn signs(output: &str) -> Vec<Sign> {
    read(&job(), output.as_bytes(), Some(0)).0
}

fn end(output: &str, code: i32) -> AgentEnd {
    read(&job(), output.as_bytes(), Some(code)).1
}

/// The lines with something changed in the last one that is of this kind.
fn with(output: &str, kind: &str, change: impl Fn(&mut Value)) -> String {
    let mut events: Vec<Value> = output
        .lines()
        .map(|line| serde_json::from_str(line).expect("JSON"))
        .collect();
    let event = events.iter_mut().rfind(|event| event["type"] == kind);
    change(event.expect("such an event"));
    events.iter().map(|event| format!("{event}\n")).collect()
}

/// A run whose result has these fields.
fn result(fields: &Value) -> String {
    with(BUILD, "result", |result| {
        for (name, value) in fields.as_object().expect("fields") {
            result[name] = value.clone();
        }
    })
}

/// Whether another try may help, and why it failed.
fn failure(end: &AgentEnd) -> (bool, &str) {
    let StepEnd::Failed { why, again } = &end.end else {
        panic!("not failed: {end:?}");
    };
    // The question to the user has all of it.
    let need = Need::StepFailed {
        step: Step::Build,
        why: why.clone(),
    };
    let shown = format!("\"{}\". ", why.replace('"', "'"));
    assert!(need.to_string().contains(&shown), "{need}");
    assert!(!why.ends_with('.'), "{why}");
    (*again, why)
}
