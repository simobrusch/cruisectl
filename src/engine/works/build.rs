//! The step in which an agent changes the files.

use serde_json::{Value, json};
use uuid::Uuid;

use super::outside::{Built, Reading};
use super::words::{CANNOT, cannot, no_answer};
use crate::domain::weakened::{ControlFile, SeenChange, WeakChange};
use crate::domain::work::{Open, Spent, Step, WeakId};
use crate::store::{StepLine, StepPart};

const TASK: &str = "Build the whole story in this folder now, with tests for it.";
/// For everybody who changes the files.
pub(super) const RULES: &str = "Rules:\n\
    - Never change, skip or delete a test to make it pass. Change one that is there only if the \
    story changes what it tests.\n\
    - Never weaken a check: leave the settings of tests, linters and workflows as they are, and \
    silence no warnings.\n\
    - Don't commit, don't push, don't use `git stash` and don't change the branch. After the \
    tests have passed, your files are committed for you: all but those that Git ignores. So leave \
    none of your own that don't belong to the story.\n\
    - The folder can have changes of somebody else that are committed nowhere. Unless the user \
    asks for it here, never take back or delete a change if you can't tell that an agent made \
    it. Leave it as it is.\n\
    - Change only what the story needs.";
const ONE_PART: &str = "Your answer has only one part.";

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

    /// As the end of a task.
    pub fn words(&self) -> String {
        match self {
            Self {
                is_wanted: false, ..
            } => String::new(),
            Self {
                is_complete: true, ..
            } => format!("\n\n{UNDO}"),
            _ => format!("\n\n{UNDO_ALL}"),
        }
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

/// Whether an agent has begun to change files before this step, for the same push. `steps`
/// are in their order.
pub(super) fn has_begun(steps: &[StepLine], now: Uuid) -> bool {
    let had_no_agent = |step: Uuid| {
        steps.iter().any(|line| {
            let end = matches!(&line.part, StepPart::Ended { spent, .. } if *spent == Some(Spent::NO_AGENT));
            line.step == step && end
        })
    };
    let began = steps.iter().rev().filter_map(|line| match &line.part {
        StepPart::Began(record) if record.id != now && !had_no_agent(record.id) => {
            Some(record.step)
        }
        _ => None,
    });
    let mut since_push = began.take_while(|step| !matches!(step, Step::Push | Step::MergeMain));
    since_push.any(|step| matches!(step, Step::Build | Step::Fix))
}

pub(super) fn task(undo: &Undo) -> String {
    let undo = undo.words();
    format!("{TASK} {RULES}\n\n{ONE_PART} {CANNOT}{undo}")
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
        None => Reading::Built(Built::default()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::fixtures::at;
    use crate::domain::work::{Before, StepEnd, StepRecord};
    use crate::store::StepResult;

    fn began(number: u128, step: Step) -> StepLine {
        let id = Uuid::from_u128(number);
        let record = StepRecord {
            id,
            step,
            attempt: 1,
            before: Before::default(),
            began: at(1),
            is_left: false,
            is_stopped: false,
            is_counted: false,
            is_gone: false,
            why: None,
        };
        StepLine {
            step: id,
            part: StepPart::Began(Box::new(record)),
        }
    }

    /// What was pushed or merged since is no half of anything.
    #[test]
    fn only_what_began_since_the_last_push_is_an_earlier_try() {
        for (steps, expected) in [
            (vec![Step::Plan, Step::Build], false),
            (vec![Step::Build, Step::Build], true),
            (vec![Step::Build, Step::Test, Step::Fix], true),
            (vec![Step::Build, Step::Push, Step::Fix], false),
            (vec![Step::Build, Step::MergeMain, Step::Fix], false),
            (vec![Step::Push, Step::Fix, Step::Test, Step::Fix], true),
        ] {
            let lines = steps.iter().zip(1..).map(|(step, nth)| began(nth, *step));
            let now = Uuid::from_u128(steps.len() as u128);
            let has = has_begun(&lines.collect::<Vec<_>>(), now);
            assert_eq!(has, expected, "{steps:?}");
        }
    }

    /// If nobody knows how it ended, one can have changed something.
    #[test]
    fn a_step_without_an_agent_is_no_earlier_try() {
        let ended = |spent| StepLine {
            step: Uuid::from_u128(1),
            part: StepPart::Ended {
                result: StepResult::Said(StepEnd::Stalled),
                spent,
                at: at(2),
            },
        };
        let of_agent = Spent {
            seconds: 1,
            ..Spent::NO_AGENT
        };
        for (end, expected) in [
            (None, true),
            (Some(ended(None)), true),
            (Some(ended(Some(Spent::default()))), true),
            (Some(ended(Some(of_agent))), true),
            (Some(ended(Some(Spent::NO_AGENT))), false),
        ] {
            let first = [began(1, Step::Fix)].into_iter().chain(end);
            let lines: Vec<StepLine> = first.chain([began(2, Step::Fix)]).collect();
            assert_eq!(has_begun(&lines, Uuid::from_u128(2)), expected, "{lines:?}");
        }
    }
}
