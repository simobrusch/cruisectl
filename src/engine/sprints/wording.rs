//! What the user reads about a change of a sprint.

use crate::domain::{SprintItem, StoryKey};
use crate::engine::text::{MAX_NAMED, one_line};
use crate::ports::PortError;

pub(super) fn question(name: &str, active: &[String]) -> String {
    let start = match active {
        [] => format!("Start {name}?"),
        [one] => format!("{one} is still active. Start {name} as well?"),
        more => format!("{} are still active. Start {name} as well?", listed(more)),
    };
    format!("{start} The whole team sees this.")
}

pub(super) fn active_already(name: &str) -> String {
    format!("{name} is active already.")
}

pub(super) fn changed(name: &str) -> String {
    format!("Somebody changed {name} in the meantime. Look at it again.")
}

/// `what` is such as "was started".
pub(super) fn unclear(name: &str, what: &str, error: &PortError) -> String {
    let why = one_line(&error.to_string());
    format!("{why} It's unclear whether {name} {what}. Look at it again before the next try.")
}

pub(super) fn stays_open(name: &str, why: &str) -> String {
    format!("{name} stays open. {why}")
}

/// For what is still in the sprint after everything should have left.
pub(super) fn still_open(name: &str, left: &[&SprintItem]) -> String {
    let keys: Vec<&StoryKey> = left.iter().map(|item| &item.key).collect();
    let are = if keys.len() == 1 { "is" } else { "are" };
    format!(
        "{name} stays open, because {} {are} still open in it. Look at it again.",
        some(&keys)
    )
}

pub(super) fn blocked(name: &str, sub_tasks: &[SprintItem]) -> String {
    let keys: Vec<&StoryKey> = sub_tasks.iter().map(|item| &item.key).collect();
    let (what, them) = match keys.len() {
        1 => ("is an open sub-task of a story that is done", "it"),
        _ => ("are open sub-tasks of stories that are done", "them"),
    };
    format!(
        "{name} can't be completed yet: {} {what}. Finish {them} first.",
        some(&keys)
    )
}

/// `place` is where the stories of this board went.
pub(super) fn completed(
    name: &str,
    open: &[SprintItem],
    place: &str,
    elsewhere: &[SprintItem],
) -> String {
    let mut text = vec![format!("Completed {name}.")];
    if !open.is_empty() {
        text.push(format!("{} went to {place}.", who(open)));
    }
    match elsewhere {
        [] => {}
        [one] => text.push(format!("{} of another board went to its backlog.", one.key)),
        more => text.push(format!(
            "{} of other boards went to their backlogs.",
            who(more)
        )),
    }
    text.join(" ")
}

fn who(items: &[SprintItem]) -> String {
    let keys: Vec<StoryKey> = items.iter().map(|item| item.key.clone()).collect();
    crate::engine::text::who(&keys)
}

/// The first ones by name, and how many more there are.
fn some(keys: &[&StoryKey]) -> String {
    let mut names: Vec<String> = keys
        .iter()
        .take(MAX_NAMED)
        .map(ToString::to_string)
        .collect();
    if keys.len() > MAX_NAMED {
        names.push(format!("{} more", keys.len() - MAX_NAMED));
    }
    listed(&names)
}

fn listed(names: &[String]) -> String {
    match names {
        [first @ .., last] if !first.is_empty() => format!("{} and {last}", first.join(", ")),
        _ => names.concat(),
    }
}
