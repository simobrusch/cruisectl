//! What the engine tells the user.

use crate::domain::{Sprint, StoryKey};
use crate::ports::{PortError, Refusal};
use crate::protocol::ActionOutcome;

pub const OFFLINE: &str = "You're offline. Nothing was changed.";
pub const NOTHING_TO_UNDO: &str = "Nothing to undo.";
pub const STOPPING: &str = "The engine is stopping.";
pub const NOT_SENT: &str = "This wasn't sent to Jira.";
pub const ACCOUNT_CHANGED: &str = "This wasn't sent to Jira, because the account changed.";
pub const ACCOUNT_CHANGED_MEANWHILE: &str = "The account changed before Jira had answered, so it's \
    unclear whether this worked.";
pub const OVERTAKEN: &str = "Someone else moved a story in the meantime.";
pub const NO_STORY: &str = "No story was chosen.";
pub const OLD_PLACES: &str = "where they were";
pub const NO_DATA: &str = "Jira sent no data. Sync again.";
pub const OTHER_PLACE: &str = "another place";

pub const REPORT: &str = "Something went wrong in cruisectl. Please report this.";

const MAX_CHARS: usize = 300;
/// A text names at most this many stories or ranks, and counts more of them.
pub const MAX_NAMED: usize = 3;

/// The stories for the user.
pub fn who(keys: &[StoryKey]) -> String {
    if keys.len() > MAX_NAMED {
        return format!("{} stories", keys.len());
    }
    let keys: Vec<String> = keys.iter().map(ToString::to_string).collect();
    keys.join(", ")
}

pub fn missing(key: &StoryKey) -> String {
    format!("Can't find {key}.")
}

pub fn busy(key: &StoryKey) -> String {
    format!("{key} is still being changed. Try again in a moment.")
}

/// For a change that waited. The one before it was refused or is unclear, or
/// the user has to answer a question first.
pub fn not_sent_after(keys: &[StoryKey]) -> String {
    let names = all_names(keys);
    if keys.len() == 1 {
        format!("{names}: the next change wasn't sent, because the one before it wasn't confirmed.")
    } else {
        format!(
            "{names}: the next changes weren't sent, because the one before them wasn't confirmed."
        )
    }
}

/// For changes that waited while Jira gave no answer at all.
pub fn not_sent_in_silence(keys: &[StoryKey]) -> String {
    let names = all_names(keys);
    let what = if keys.len() == 1 {
        format!("The change of {names} wasn't")
    } else {
        format!("The changes of {names} weren't")
    };
    format!("{what} sent, because Jira didn't answer.")
}

/// For a change that still waited at a stop.
pub fn not_sent(keys: &[StoryKey]) -> String {
    let names = all_names(keys);
    if keys.len() == 1 {
        format!("{names}: the last change wasn't sent to Jira.")
    } else {
        format!("{names}: the last changes weren't sent to Jira.")
    }
}

/// Every story, however many: their cards go back, and the user has to know
/// which ones.
fn all_names(keys: &[StoryKey]) -> String {
    let names: Vec<String> = keys.iter().map(StoryKey::to_string).collect();
    without_breaks(&names.join(", "))
}

/// For an undo of changes that still waited.
pub fn dropped(keys: &[StoryKey]) -> String {
    let who = who(keys);
    if keys.len() == 1 {
        format!("The change of {who} wasn't sent yet, so it was dropped.")
    } else {
        format!("The changes of {who} weren't sent yet, so they were dropped.")
    }
}

/// For a yes to a question about an undo.
pub fn too_late_to_undo(keys: &[StoryKey]) -> String {
    let who = who(keys);
    format!("The change of {who} can't be undone any more.")
}

pub fn moved_by_someone(key: &StoryKey, place: &str) -> String {
    format!("{key} is now in {place}. Someone else moved it.")
}

/// For an undo of a move, if the story is not where that move put it.
pub fn not_undoable(key: &StoryKey, place: &str) -> String {
    format!("{key} is now in {place}, so this can't be undone.")
}

pub fn no_answer(service: &str) -> String {
    format!("{service} didn't answer in time.")
}

pub fn broken(service: &str) -> String {
    format!("{service} couldn't be read because of a bug in cruisectl. Please report this.")
}

pub fn before_itself(key: &StoryKey) -> String {
    format!("Can't rank {key} before itself.")
}

pub const SLOW_DISK: &str = "The disk took too long.";

/// For a change that must not be sent without its log entry.
pub fn not_logged(why: &str) -> String {
    let why = one_line(why);
    format!("The action log couldn't be saved, so this wasn't sent to Jira. {why}")
}

pub fn unchanged(why: &str) -> String {
    format!("{why} Nothing was changed.")
}

/// Adds the steps that Jira made, and those that it never got.
pub fn with_rest(why: &str, done: &str, left: &str) -> String {
    let mut text = why.to_string();
    for (what, steps) in [("Done", done), ("Not done", left)] {
        if !steps.is_empty() {
            text.extend([" ", what, ": ", steps, "."]);
        }
    }
    text.trim_start().into()
}

pub fn other_list(key: &StoryKey) -> String {
    format!("{key} is in another list.")
}

/// For a change that Jira may or may not have made, as a whole or in part.
/// Without an `error`, Jira did not answer. `checked` if a sync came after it.
pub fn unclear(target: &str, error: Option<&PortError>, in_part: bool, checked: bool) -> String {
    let error = error.map(|error| one_line(&error.to_string()));
    let what = match (error, in_part) {
        (None, false) => "Jira didn't answer, so it's unclear whether this worked.".into(),
        (None, true) => "Jira didn't answer. Some stories may have moved.".into(),
        (Some(error), false) => format!("{error} It's unclear whether this worked."),
        (Some(error), true) => format!("{error} Some stories may have moved."),
    };
    let next = if checked {
        "The board shows what Jira says now."
    } else {
        "Sync to check."
    };
    format!("{target}: {what} {next}")
}

/// Only an undo has several steps.
pub fn partly_undone(why: &str) -> String {
    format!("Only partly undone. {why}")
}

/// Stories that were refused for the same reason are named together.
pub fn refused(stories: &[Refusal]) -> String {
    let mut reasons: Vec<(&str, Vec<String>)> = Vec::new();
    for story in stories {
        let key = story.key.to_string();
        match reasons.iter_mut().find(|(why, _)| *why == story.why) {
            Some((_, keys)) => keys.push(key),
            None => reasons.push((&story.why, vec![key])),
        }
    }
    let lines = reasons.iter().map(|(why, keys)| match keys.as_slice() {
        [key] if why.split(' ').next() == Some(key) => (*why).to_string(),
        _ => format!("{}: {why}", keys.join(", ")),
    });
    lines.collect::<Vec<_>>().join(" ")
}

pub fn which_way(key: &StoryKey, place: &str) -> String {
    one_line(&format!("Which way should {key} go to {place}?"))
}

/// For an undo that Jira has a question about.
pub fn undo_in_jira(error: &PortError, key: &StoryKey, place: &str) -> String {
    let why = format!("{error} An undo can't ask you for that, so move {key} to {place} in Jira.");
    one_line(&unchanged(&why))
}

/// How an outcome reads in the log.
pub fn result(outcome: &ActionOutcome) -> String {
    match outcome {
        ActionOutcome::Failed(why) => why.clone(),
        ActionOutcome::Choose { options, .. } => {
            let error = PortError::Choose(options.clone());
            one_line(&unchanged(&error.to_string()))
        }
        ActionOutcome::NeedsFields(fields) => {
            let error = PortError::NeedsFields(fields.clone());
            one_line(&unchanged(&error.to_string()))
        }
        ActionOutcome::Done(_) | ActionOutcome::NeedsConfirmation(_) => "ok".into(),
    }
}

pub fn sprint_name(id: Option<u64>, sprints: &[Sprint]) -> String {
    let Some(id) = id else {
        return "the backlog".into();
    };
    let sprint = sprints.iter().find(|sprint| sprint.id == id);
    sprint.map_or_else(|| format!("sprint {id}"), |sprint| sprint.name.clone())
}

/// Makes a text from outside safe to show and to log: one line, not endless.
pub fn one_line(text: &str) -> String {
    let line = without_breaks(text);
    match line.char_indices().nth(MAX_CHARS) {
        Some((end, _)) => format!("{}…", &line[..end]),
        None => line,
    }
}

fn without_breaks(text: &str) -> String {
    let spaced: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    spaced.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// How an action reads in the log and in the message line.
#[derive(Clone, Debug)]
pub struct Label {
    /// For the log, such as `move to Done`.
    pub what: String,
    /// Every story, however many; `None` when there was nothing to undo.
    pub target: Option<String>,
    /// For the user once it worked.
    pub done: String,
}

impl Label {
    /// `place` completes "move …", such as `to Done`.
    pub fn new(keys: &[StoryKey], place: &str) -> Self {
        let who = match keys {
            [key] => key.to_string(),
            _ => format!("{} stories", keys.len()),
        };
        Self {
            what: one_line(&format!("move {place}")),
            target: (!keys.is_empty()).then(|| all_names(keys)),
            done: one_line(&format!("Moved {who} {place}.")),
        }
    }

    pub fn undo(keys: &[StoryKey], place: &str) -> Self {
        let label = Self::new(keys, place);
        Self {
            what: format!("undo: {}", label.what),
            done: label.done.replacen("Moved", "Undone: moved", 1),
            ..label
        }
    }

    /// For an undo that never got as far as knowing its way back.
    pub fn refused_undo(keys: &[StoryKey]) -> Self {
        Self {
            what: "undo".into(),
            ..Self::new(keys, "")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sprint_without_a_name_shows_its_number() {
        assert_eq!(sprint_name(Some(7), &[]), "sprint 7");
        assert_eq!(sprint_name(None, &[]), "the backlog");
    }

    #[test]
    fn long_texts_are_cut_between_characters() {
        let text = one_line(&"ü".repeat(400));

        assert_eq!(text, format!("{}…", "ü".repeat(300)));
    }

    #[test]
    fn the_log_names_every_story() {
        let keys: Vec<StoryKey> = (100..150).map(|n| StoryKey(format!("PAY-{n}"))).collect();

        let target = Label::new(&keys, "to Done").target.expect("target");

        let named: Vec<&str> = target.split(", ").collect();
        assert_eq!(named.len(), 50);
        assert_eq!(named[49], "PAY-149");
    }

    #[test]
    fn a_strange_key_stays_on_one_line() {
        let label = Label::new(&[StoryKey("PAY-1\n\u{1b}[2J".into())], "to Done");

        assert_eq!(label.target.expect("target"), "PAY-1 [2J");
    }
}
