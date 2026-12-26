//! The recorded lines are written by hand, after the program text of `OpenCode` 2.6.7.

mod command;
mod endings;
mod events;

use std::time::Duration;

use jiff::Timestamp;
use serde_json::{Value, json};

use super::{Count, OpenCode, Total};
use crate::agent::lines::Lines;
use crate::agent::program::Program as _;
use crate::agent::samples::{CONVERSATION, job};
use crate::agent::{AgentEnd, PriceOf, Rights, Sign, StepJob};
use crate::ai::Program;
use crate::domain::work::{Conversation, Need, Spent, Step, StepEnd};

const NOW: Timestamp = Timestamp::constant(1_798_030_000, 0);
/// What we measured, which isn't what the lines say.
const TOOK: Duration = Duration::from_millis(95_900);
const BUILD: &str = include_str!("lines/build.jsonl");
const PLAN: &str = include_str!("lines/plan.jsonl");

fn writer() -> StepJob {
    let mut job = job();
    job.choice.program = Program::OpenCode;
    job.choice.allowed = vec![Program::OpenCode];
    job.choice.model = Some("anthropic/claude-sonnet-5".into());
    job
}

fn reader() -> StepJob {
    StepJob {
        rights: Rights::Read,
        shape: Some(json!({
            "type": "object",
            "required": ["steps", "cannot"],
            "properties": {"steps": {"type": "array"}, "cannot": {"type": ["string", "null"]}},
        })),
        ..writer()
    }
}

fn going_on() -> StepJob {
    StepJob {
        conversation: Conversation {
            id: CONVERSATION,
            is_started: true,
        },
        ..writer()
    }
}

fn program(job: &StepJob) -> OpenCode {
    let program = OpenCode::new(job).unwrap_or_else(|why| panic!("{why}"));
    OpenCode {
        now: || NOW,
        ..program
    }
}

/// Reads the output and returns all signs, and the end with this exit code.
fn read(job: &StepJob, output: &[u8], code: Option<i32>) -> (Vec<Sign>, AgentEnd) {
    let mut program = program(job);
    let mut lines = Lines::default();
    let mut signs = Vec::new();
    for part in output.chunks(1000) {
        let found = lines.take(part);
        signs.extend(found.iter().flat_map(|line| program.read(line)));
    }
    signs.extend(lines.last().iter().flat_map(|line| program.read(line)));
    // The conversation has cost what the turns did.
    let total = Total {
        dollars: Duration::from_micros(program.micro_dollars.unwrap_or(0)).as_secs_f64(),
        tokens: program.tokens.unwrap_or(0),
    };
    program.count(Count::All(total));
    (signs, program.end(code, TOOK))
}

/// What the step has used up if the conversation says this about it.
fn with_count(output: &str, count: Count) -> Spent {
    let mut program = program(&writer());
    for line in output.lines() {
        program.read(line.as_bytes());
    }
    program.count(count);
    program.end(Some(0), TOOK).spent
}

fn total(dollars: f64, tokens: u64) -> Total {
    Total { dollars, tokens }
}

/// The lines, in which the last turn says these texts, one event each.
fn saying(output: &str, texts: &[&str]) -> String {
    let mut lines: Vec<String> = output.lines().map(Into::into).collect();
    let last = lines.iter().rposition(|line| line.contains("\"text\""));
    let last = last.expect("a text");
    let mut event: Value = serde_json::from_str(&lines[last]).expect("JSON");
    let said: Vec<_> = texts
        .iter()
        .map(|text| {
            event["part"]["text"] = json!(text);
            event.to_string()
        })
        .collect();
    lines.splice(last..=last, said);
    lines.join("\n") + "\n"
}

fn signs(output: &str) -> Vec<Sign> {
    read(&writer(), output.as_bytes(), Some(0)).0
}

fn end(output: &str, code: i32) -> AgentEnd {
    read(&writer(), output.as_bytes(), Some(code)).1
}

/// The lines with something changed in the last one of this kind.
fn with(output: &str, kind: &str, change: impl Fn(&mut Value)) -> String {
    let mut events: Vec<Value> = output
        .lines()
        .map(|line| serde_json::from_str(line).expect("JSON"))
        .collect();
    let event = events.iter_mut().rfind(|event| event["type"] == kind);
    change(event.expect("such an event"));
    events.iter().map(|event| format!("{event}\n")).collect()
}

/// The first turn of a run, and then this error, with which the program ends.
fn error(kind: &str, message: &str) -> String {
    let first: Vec<_> = BUILD.lines().take(4).collect();
    let error = json!({"type": "error", "error": {"type": kind, "message": message}});
    format!("{}\n{error}\n", first.join("\n"))
}

/// Whether another try may help, and why it failed.
fn failure(end: &AgentEnd) -> (bool, &str) {
    let StepEnd::Failed { why, again } = &end.end else {
        panic!("not failed: {end:?}");
    };
    (*again, fits(why))
}

/// The question to the user has all of it.
fn fits(why: &str) -> &str {
    let need = Need::StepFailed {
        step: Step::Build,
        why: why.into(),
    };
    let shown = format!("\"{}\". ", why.replace('"', "'"));
    assert!(need.to_string().contains(&shown), "{need}");
    assert!(!why.ends_with('.') && why.len() <= 100, "{why}");
    why
}
