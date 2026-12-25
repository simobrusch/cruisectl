//! What the engine says about an edit.

use crate::domain::{Conflict, OpenStory, Replaced, SavedChange, StoryChange, TEXT, named, quoted};
use crate::engine::text::{Label, one_line};

pub(super) const KEPT: &str = "These changes are from before and aren't in Jira yet.";
/// Longer values are cut in the log.
const LONGEST_VALUE: usize = 60;

pub(super) fn changed_since(names: &[String]) -> String {
    let names = names.join(", ");
    format!("Somebody changed this in Jira since you began: {names}.")
}

pub(super) fn locked_since(names: &[String]) -> String {
    let names = names.join(", ");
    format!("You can't change this any more, so it won't be saved: {names}.")
}

/// What the user typed in fields that can't be changed any more.
pub(super) fn held_back(story: &OpenStory, ids: &[String]) -> String {
    let names = names(story, ids);
    format!(
        "You can't change this any more: {names}. What you typed there stays here, so you can \
         copy it or throw it away."
    )
}

/// How the change reads in the log: short values with the old and the new one.
pub(super) fn label(story: &OpenStory, change: &StoryChange, is_undo: bool) -> Label {
    let part = |id: &String| {
        let name = story.name_of(id);
        if id == TEXT {
            return format!("{name} changed");
        }
        let value = |values: &crate::domain::StoryValues| {
            cut(&story.shown(id, values.get(id).unwrap_or(&serde_json::Value::Null)))
        };
        format!(
            "{name}: {} → {}",
            value(&change.before),
            value(&change.after)
        )
    };
    let parts: Vec<String> = change.after.keys().map(part).collect();
    let (what, done) = if is_undo {
        ("undo: edit", "Undone: the last change of")
    } else {
        ("edit", "Saved")
    };
    Label {
        what: one_line(&format!("{what}. {}", parts.join("; "))),
        target: Some(change.key.to_string()),
        done: format!("{done} {}.", change.key),
    }
}

fn cut(text: &str) -> String {
    match text.char_indices().nth(LONGEST_VALUE) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.into(),
    }
}

/// Shows all versions of what both changed.
pub(super) fn conflict_question(
    story: &OpenStory,
    change: &StoryChange,
    conflicts: &[Conflict],
) -> String {
    let null = serde_json::Value::Null;
    let parts = conflicts.iter().map(|conflict| {
        let id = &conflict.field;
        let shown =
            |values: &crate::domain::StoryValues| story.shown(id, values.get(id).unwrap_or(&null));
        let (old, mine) = match &conflict.text {
            Some((old, mine)) => (old.clone(), mine.clone()),
            None => (shown(&change.before), shown(&change.after)),
        };
        let theirs = conflict.theirs.as_str();
        let name = field_name(story, id);
        format!(
            "{name}\n{}\n{}\n{}",
            version("Before", &old),
            version("In Jira now", theirs),
            version("Yours", &mine)
        )
    });
    let parts: Vec<String> = parts.collect();
    format!(
        "Somebody changed the same as you in {}. Nothing was sent.\n\n{}\n\n\
         Replace this with yours? All else that others changed stays. With no, you go on \
         writing.",
        story.key,
        parts.join("\n\n")
    )
}

/// Whoever wrote it, its lines can't pass for the ones of this question.
fn version(name: &str, text: &str) -> String {
    format!("{name}:\n{}", quoted(text))
}

pub(super) fn drops_question(names: &[String]) -> String {
    format!(
        "This would be gone from the description:\n{}\nJira may delete a file that is in no \
         text any more. Save it without this?",
        quoted(&names.join("\n"))
    )
}

/// What others wrote at the same moment, to go on a sentence with. `None` if
/// nothing was replaced.
pub(super) fn replaced(story: &OpenStory, all: &[Replaced]) -> Option<String> {
    let parts = all.iter().map(|one| {
        let name = field_name(story, &one.field);
        let how = if one.field == TEXT {
            ", in the notation of Jira's history"
        } else {
            ""
        };
        format!(
            "{name} by {}{how}:\n{}",
            one_line(&one.who),
            quoted(&one.text)
        )
    });
    let parts: Vec<String> = parts.collect();
    (!parts.is_empty()).then(|| {
        format!(
            "somebody saved this at the same moment, and it was replaced:\n\n{}\n\n\
             Jira's history of the story has it too.",
            parts.join("\n\n")
        )
    })
}

pub(super) fn has_change(story: &OpenStory, shown: &str) -> String {
    format!("{} has a change of yours. But {shown}", story.key)
}

/// Someone else chose it, so it stands in quotation marks.
pub(super) fn field_name(story: &OpenStory, id: &str) -> String {
    named(&one_line(story.name_of(id)))
}

/// The names of these fields, such as `“Title”, “Labels”`.
pub(super) fn names(story: &OpenStory, ids: &[String]) -> String {
    let names: Vec<String> = ids.iter().map(|id| field_name(story, id)).collect();
    names.join(", ")
}

/// What is known of a change that Jira took. `done` is the start.
pub(super) fn saved_text(story: &OpenStory, saved: &SavedChange, done: &str) -> String {
    let mut text = String::from(done);
    if saved.is_merged {
        text += " The description also has what somebody else changed meanwhile.";
    }
    if !saved.differs.is_empty() {
        let names = names(story, &saved.differs);
        text = format!("{text} Jira has something else than you typed in: {names}. Look at it.");
    }
    text += &beside(story, &saved.replaced, saved.is_unchecked);
    for (field, why) in &saved.refused {
        text = format!("{text} Not saved: {}. {why}", field_name(story, field));
    }
    text
}

/// What is known of others who saved at the same moment, with a space before.
pub(super) fn beside(story: &OpenStory, replaced: &[Replaced], is_unchecked: bool) -> String {
    let mut text = String::new();
    if is_unchecked {
        text += " It's unknown whether somebody else saved the same at that moment.";
    }
    for one in replaced {
        let name = field_name(story, &one.field);
        let who = one_line(&one.who);
        text = format!("{text} A change by {who} was replaced: {name}.");
    }
    text
}
