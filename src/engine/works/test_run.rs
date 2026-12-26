//! What our tests said about the files of a work, as it is kept.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::outside::Tested;
use crate::agent::TestStop;
use crate::clean::{clean, clean_lines};
use crate::domain::work::{SeenTests, TestsEnd, Tree};
use crate::store::{Loaded, Note};

/// There is only one for each work: the last one counts.
const ID: &str = "tests";
const VERSION: u32 = 1;
/// In bytes, of what the user sees of it.
const MOST_OUTPUT: usize = 64 * 1024;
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

/// The last run. An error means that nobody can read what it said.
fn last(notes: &Loaded<Note>) -> Result<Option<Kept>, ()> {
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
    serde_json::from_value(note.json.clone()).map_err(drop)
}

/// The last run, for the user. An error means the same as in [`failure`].
pub(super) fn seen(notes: &Loaded<Note>) -> Result<Option<SeenTests>, ()> {
    let Some(kept) = last(notes)? else {
        return Ok(None);
    };
    let how = match (kept.passed, kept.code) {
        (None, _) => TestsEnd::NotRun,
        (Some(true), _) => TestsEnd::Passed,
        _ if kept.is_time_up => TestsEnd::TimeUp,
        (_, Some(code)) => TestsEnd::Code(code),
        (_, None) => TestsEnd::Signal,
    };
    Ok(Some(SeenTests {
        command: kept.command.as_deref().map(clean),
        how,
        output: clean_lines(end_of(&kept.output, MOST_OUTPUT)),
        blocked: kept.blocked.iter().map(|text| clean(text)).collect(),
        is_memory_open: kept.is_memory_open,
        at: kept.at,
    }))
}

/// At most so many bytes from the end.
fn end_of(text: &str, most: usize) -> &str {
    let from = text.len().saturating_sub(most);
    let from = (from..=text.len()).find(|at| text.is_char_boundary(*at));
    &text[from.unwrap_or(0)..]
}

/// How the last run failed, for the agent that has to repair it. An error means that
/// nobody can read what it said.
pub(super) fn failure(notes: &Loaded<Note>) -> Result<Option<Value>, ()> {
    let failed = last(notes)?.filter(|kept| kept.passed == Some(false));
    let Some(kept) = failed else {
        return Ok(None);
    };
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

    /// The rest is counted, so that nobody takes a test for missing.
    #[test]
    fn a_reviewer_gets_only_so_many_names_of_tests() {
        let tree = Tree("t1".into());
        let run = None;
        let tested = Tested {
            tree: tree.clone(),
            run,
        };
        let mut note = note(&tested, Timestamp::UNIX_EPOCH);
        let name = "a".repeat(1024);
        note.json["names"] = json!(vec![name.clone(); 70]);
        let notes = Loaded {
            items: vec![note],
            problems: Vec::new(),
        };

        let said = said_about(&notes, &tree).expect("it is about these files");

        assert_eq!(said["names"], json!(vec![name; 64]));
        assert_eq!(said["more_names"], 6);
    }
}
