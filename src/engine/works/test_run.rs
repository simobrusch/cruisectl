//! What our tests said about the files of a work, as it is kept.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::outside::Tested;
use crate::agent::TestStop;
use crate::domain::work::Tree;
use crate::store::{Loaded, Note};

/// There is only one for each work: the last one counts.
const ID: &str = "tests";
const VERSION: u32 = 1;
/// In bytes, for a reviewer.
const MOST_NAMES: usize = 64 * 1024;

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

/// What the last run said, for a reviewer of exactly these files. `None` if it was about
/// others, or if nobody can read it.
pub(super) fn said_about(notes: &Loaded<Note>, files: &Tree) -> Option<Value> {
    let note = notes.items.iter().find(|note| note.id == ID)?;
    let note = (note.version == VERSION).then(|| note.json.clone())?;
    let kept: Kept = serde_json::from_value(note).ok()?;
    if kept.tree != *files {
        return None;
    }
    let mut size = 0;
    let fits = |name: &&String| {
        size += name.len();
        size <= MOST_NAMES
    };
    let names: Vec<&String> = kept.names.iter().take_while(fits).collect();
    Some(json!({
        "command": kept.command,
        "passed": kept.passed,
        "names": names,
        "more_names": kept.names.len() - names.len(),
    }))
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
