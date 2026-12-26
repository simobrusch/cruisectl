//! The step in which an agent only looks around and says what it would do.

use jiff::Timestamp;
use serde_json::{Value, json};

use super::outside::Reading;
use super::words::{CANNOT, cannot, no_answer};
use crate::domain::work::{StepEnd, Yield};
use crate::store::{StepLine, StepPart, StepResult};

const TASK: &str = "Make a plan for this story. You can only read now, and you build it in the \
    next step. Look at the code first, so that the plan fits into it. Your answer has:\n\
    - `steps`: what to do, one after the other, in short sentences.\n\
    - `tests`: what the tests will show, with at least one for each criterion of the story.\n\
    - `risks`: what can go wrong, and what you aren't sure of. The user reads it. It can be \
    empty.";

pub(super) fn task() -> String {
    format!("{TASK}\n- {CANNOT}")
}

pub(super) fn shape() -> Value {
    let list = json!({ "type": "array", "items": { "type": "string" } });
    json!({
        "type": "object",
        "properties": {
            "steps": list,
            "tests": list,
            "risks": list,
            "cannot": { "type": ["string", "null"] },
        },
        "required": ["steps", "tests", "risks", "cannot"],
        "additionalProperties": false,
    })
}

pub(super) fn read(answer: &Value) -> Reading {
    if let Some(why) = cannot(answer) {
        return Reading::GaveUp(why);
    }
    let steps = texts(&answer["steps"]);
    if steps.is_empty() {
        return no_answer("the agent gave no plan");
    }
    let list = |name: &str, lines: Vec<String>| {
        (!lines.is_empty()).then(|| format!("{name}\n{}", lines.join("\n")))
    };
    let steps = steps.iter().zip(1..);
    let steps = steps.map(|(step, number)| format!("{number}. {step}"));
    let points = |name: &str| {
        let texts = texts(&answer[name]);
        texts.iter().map(|text| format!("- {text}")).collect()
    };
    let parts = [
        list("Steps", steps.collect()),
        list("Tests", points("tests")),
        list("Risks", points("risks")),
    ];
    let parts: Vec<String> = parts.into_iter().flatten().collect();
    Reading::Plan(parts.join("\n\n"))
}

fn texts(list: &Value) -> Vec<&str> {
    let texts = list.as_array().into_iter().flatten();
    let texts = texts.filter_map(Value::as_str).map(str::trim);
    texts.filter(|text| !text.is_empty()).collect()
}

/// The newest plan of a work, and when it was made.
pub(super) fn newest(steps: &[StepLine]) -> Option<(&str, Timestamp)> {
    steps.iter().rev().find_map(|line| match &line.part {
        StepPart::Ended {
            result: StepResult::Said(StepEnd::Done(Yield::Plan(text))),
            at,
            ..
        } => Some((text.as_str(), *at)),
        _ => None,
    })
}
