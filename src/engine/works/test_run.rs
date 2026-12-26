//! What our tests said about the files of a work, as it is kept.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::outside::Tested;
use crate::agent::TestStop;
use crate::domain::pr_text::TestsRun;
use crate::domain::work::Tree;
use crate::store::{Loaded, Note};

/// There is only one for each work: the last one counts.
const ID: &str = "tests";
const VERSION: u32 = 1;

#[derive(Serialize, Deserialize)]
struct Kept {
    tree: Tree,
    /// `None` if the settings named none, so nobody has tested anything.
    command: Option<String>,
    /// `None` without a command.
    passed: Option<bool>,
    is_time_up: bool,
    code: Option<i32>,
    output: String,
    /// The tests that passed, by their names.
    names: Vec<String>,
    blocked: Vec<String>,
    is_memory_open: bool,
    at: Timestamp,
}

pub(super) fn note(tested: &Tested, at: Timestamp) -> Note {
    let nothing = Kept {
        tree: tested.tree.clone(),
        command: None,
        passed: None,
        is_time_up: false,
        code: None,
        output: String::new(),
        names: Vec::new(),
        blocked: Vec::new(),
        is_memory_open: false,
        at,
    };
    let kept = match tested.run.clone() {
        None => nothing,
        Some(run) => Kept {
            passed: Some(run.has_passed()),
            command: Some(run.command),
            is_time_up: run.end.how == TestStop::TimeUp,
            code: run.end.code,
            output: run.end.output,
            names: run.end.passed,
            blocked: run.end.blocked,
            is_memory_open: run.end.is_memory_open,
            ..nothing
        },
    };
    Note {
        id: ID.into(),
        version: VERSION,
        json: json!(kept),
    }
}

/// What is known about the tests of these files. A run on others says nothing about them.
pub(super) fn state(notes: &Loaded<Note>, files: Option<&Tree>) -> TestsRun {
    let note = notes.items.iter().find(|note| note.id == ID);
    let note = note.filter(|note| note.version == VERSION);
    let kept = note.and_then(|note| serde_json::from_value::<Kept>(note.json.clone()).ok());
    match kept.filter(|kept| Some(&kept.tree) == files) {
        Some(Kept { command: None, .. }) => TestsRun::NoCommand,
        Some(Kept {
            passed: Some(true), ..
        }) => TestsRun::Passed,
        _ => TestsRun::Unknown,
    }
}

/// How the last run failed, for the agent that has to repair it. An error means that
/// nobody can read what it said.
pub(super) fn failure(notes: &Loaded<Note>) -> Result<Option<Value>, ()> {
    let Some(note) = notes.items.iter().find(|note| note.id == ID) else {
        // It can be the one that couldn't be read.
        return if notes.problems.is_empty() {
            Ok(None)
        } else {
            Err(())
        };
    };
    if note.version != VERSION {
        return Err(());
    }
    let kept: Kept = serde_json::from_value(note.json.clone()).map_err(drop)?;
    if kept.passed != Some(false) {
        return Ok(None);
    }
    let how = match kept.code {
        _ if kept.is_time_up => "It took too long and was ended".into(),
        Some(code) => format!("It ended with the code {code}"),
        None => "A signal ended it".into(),
    };
    Ok(Some(json!({
        "command": kept.command,
        "how": how,
        "output": kept.output,
        "blocked": kept.blocked,
    })))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::TestEnd;
    use crate::domain::fixtures::at;
    use crate::engine::works::outside::TestRun;

    fn kept(end: Option<(TestStop, i32)>) -> Loaded<Note> {
        let run = end.map(|(how, code)| TestRun {
            command: "just test".into(),
            end: TestEnd {
                how,
                code: Some(code),
                output: String::new(),
                passed: Vec::new(),
                is_memory_open: false,
                blocked: Vec::new(),
            },
        });
        let tree = Tree("now".into());
        Loaded {
            items: vec![note(&Tested { tree, run }, at(1))],
            problems: Vec::new(),
        }
    }

    /// Colleagues trust what a pull request says about the tests.
    #[test]
    fn only_a_run_on_the_same_files_says_that_the_tests_passed() {
        let (now, before) = (Tree("now".into()), Tree("before".into()));
        let passed = kept(Some((TestStop::Ended, 0)));
        assert_eq!(state(&passed, Some(&now)), TestsRun::Passed);
        assert_eq!(state(&passed, Some(&before)), TestsRun::Unknown);
        assert_eq!(state(&passed, None), TestsRun::Unknown);
        for end in [(TestStop::Ended, 1), (TestStop::TimeUp, 0)] {
            assert_eq!(state(&kept(Some(end)), Some(&now)), TestsRun::Unknown);
        }
        assert_eq!(state(&kept(None), Some(&now)), TestsRun::NoCommand);
        assert_eq!(state(&kept(None), Some(&before)), TestsRun::Unknown);

        let mut newer = passed;
        newer.items[0].version += 1;
        assert_eq!(state(&newer, Some(&now)), TestsRun::Unknown);
        newer.items.clear();
        assert_eq!(state(&newer, Some(&now)), TestsRun::Unknown);
    }
}
