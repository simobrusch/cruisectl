//! The step in which an agent changes the files.

use serde_json::{Value, json};
use uuid::Uuid;

use super::outside::Reading;
use super::words::{CANNOT, cannot, no_answer};
use crate::domain::work::Step;
use crate::store::{StepLine, StepPart};

const TASK: &str = "Build the whole story in this folder now, with tests for it. Rules:\n\
    - Never change, skip or delete a test to make it pass. Change one that is there only if the \
    story changes what it tests.\n\
    - Never weaken a check: leave the settings of tests, linters and workflows as they are, and \
    silence no warnings.\n\
    - Don't commit, don't push, don't use `git stash` and don't change the branch. After the \
    tests have passed, your files are committed for you: all but those that Git ignores. So leave \
    none that don't belong to the story.\n\
    - Change only what the story needs.\n\n\
    Your answer has only one part. ";

const UNDO: &str = "The user wants weakened checks to be undone. Compare all tests, checks and \
    their settings with the commit `base`. Put every check back that is missing or weaker now, \
    and repair the code where it fails then.";

/// Whether an agent has begun to change files before this step.
pub(super) fn has_begun(steps: &[StepLine], now: Uuid) -> bool {
    steps.iter().any(|line| match &line.part {
        StepPart::Began(record) => {
            record.id != now && matches!(record.step, Step::Build | Step::Fix)
        }
        StepPart::Ended { .. } => false,
    })
}

pub(super) fn task(has_undo: bool) -> String {
    let undo = if has_undo {
        format!("\n\n{UNDO}")
    } else {
        String::new()
    };
    format!("{TASK}{CANNOT}{undo}")
}

pub(super) fn shape() -> Value {
    json!({
        "type": "object",
        "properties": { "cannot": { "type": ["string", "null"] } },
        "required": ["cannot"],
        "additionalProperties": false,
    })
}

/// What it has built, only its files show.
pub(super) fn read(answer: &Value) -> Reading {
    match cannot(answer) {
        Some(why) => Reading::GaveUp(why),
        None if answer.get("cannot").is_none() => no_answer("the agent gave no answer"),
        None => Reading::Built(Vec::new()),
    }
}
