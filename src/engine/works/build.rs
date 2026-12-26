//! The step in which an agent changes the files.

use serde_json::{Value, json};
use uuid::Uuid;

use super::outside::Reading;
use super::saying;
use super::words::{CANNOT, cannot, no_answer};
use crate::domain::weakened::{ControlFile, SeenChange, WeakChange};
use crate::domain::work::{Open, Step, WeakId};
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
    Your answer has two parts.\n\n";

const UNDO: &str = "The user wants the weakened checks in `undo` to be undone. Put each check in \
    `undo` back as it is in the commit `base`, and repair the code where it fails then.";

/// For an agent that can't know which ones.
const UNDO_ALL: &str = "The user wants weakened checks to be undone. Compare all tests, checks and \
    their settings with the commit `base`. Put every check back that is missing or weaker now, \
    and repair the code where it fails then.";

/// With more, an agent does better to compare everything.
const MOST_UNDONE: usize = 100;

/// Which checks the user wants back.
pub(super) struct Undo {
    pub is_wanted: bool,
    /// Those that are known, for the agent.
    pub checks: Vec<Value>,
    pub is_complete: bool,
}

impl Undo {
    /// `seen` is what the newest inspection has found, if somebody knows it.
    pub fn of(told: &[Open], seen: Option<&[SeenChange]>) -> Self {
        let mut wanted: Vec<&WeakId> = Vec::new();
        for open in told {
            if let Open::Undo { check, .. } = open
                && !wanted.contains(&check)
            {
                wanted.push(check);
            }
        }
        let mut undo = Self {
            is_wanted: !wanted.is_empty(),
            checks: Vec::new(),
            is_complete: true,
        };
        for id in wanted {
            let mut seen = seen.unwrap_or_default().iter().map(|seen| &seen.change);
            match seen.find(|change| change.id() == id) {
                Some(WeakChange::Check(weak)) => undo.checks.push(json!({
                    "file": weak.path,
                    "line": weak.line,
                    "what": weak.words,
                    "was": weak.was,
                    "now": weak.now,
                })),
                Some(WeakChange::Controls(controls)) => {
                    undo.checks.extend(controls.files.iter().map(settings));
                    undo.is_complete &= controls.more == 0;
                }
                None => undo.is_complete = false,
            }
        }
        undo.is_complete &= undo.checks.len() <= MOST_UNDONE;
        undo.checks.truncate(MOST_UNDONE);
        undo
    }
}

/// The agent can read the lines itself.
fn settings(file: &ControlFile) -> Value {
    json!({
        "file": file.path,
        "old_file": file.old_path,
        "what": file.words.join(" "),
    })
}

/// Whether an agent has begun to change files before this step.
pub(super) fn has_begun(steps: &[StepLine], now: Uuid) -> bool {
    steps.iter().any(|line| match &line.part {
        StepPart::Began(record) => {
            record.id != now && matches!(record.step, Step::Build | Step::Fix)
        }
        StepPart::Ended { .. } => false,
    })
}

pub(super) fn task(undo: &Undo) -> String {
    let undo = match undo {
        Undo {
            is_wanted: false, ..
        } => String::new(),
        Undo {
            is_complete: true, ..
        } => format!("\n\n{UNDO}"),
        _ => format!("\n\n{UNDO_ALL}"),
    };
    format!("{TASK}{}{CANNOT}{undo}", saying::TASK)
}

pub(super) fn shape() -> Value {
    json!({
        "type": "object",
        "properties": {
            "pull_request": saying::shape(),
            "cannot": { "type": ["string", "null"] },
        },
        "required": ["pull_request", "cannot"],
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
