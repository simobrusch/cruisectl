//! What the boxes about sprints say.

use crate::domain::{Sprint, SprintItem, SprintReport};
use crate::ui::screens::id_if_needed;
use crate::ui::text::{clean, fit};

pub(super) const NEW_NAME: &str = "What is the new sprint called?";
pub(super) const GOAL: &str = "What is its goal? It can stay empty.";
pub(super) const LAST_DAY: &str = "What is its last day?";
/// Columns for a name in a title or a list.
const NAME: usize = 30;

pub(super) fn named(name: &str) -> String {
    fit(&clean(name), NAME)
}

/// An entry for a sprint in a list to choose from. `sprints` are all of the board.
pub(super) fn entry(text: String, sprint: &Sprint, sprints: &[Sprint]) -> String {
    match id_if_needed(sprints, sprint) {
        Some(id) => format!("{text}  {id}"),
        None => text,
    }
}

pub(super) fn start(name: &str) -> String {
    format!("Start {}", named(name))
}

pub(super) fn complete(name: &str) -> String {
    format!("Complete {}", named(name))
}

pub(super) fn first_day(name: &str, active: &[String]) -> String {
    let name = named(name);
    let active: Vec<String> = active.iter().map(|name| named(name)).collect();
    let note = match &active[..] {
        [] => String::new(),
        [one] => format!("{one} is still active. "),
        more => format!("{} sprints are still active. ", more.len()),
    };
    format!("{note}What is the first day of {name}?")
}

pub(super) fn where_to(open: usize) -> String {
    match open {
        1 => "Where does the open story go?".into(),
        many => format!("Where do the {many} open stories go?"),
    }
}

pub(super) fn type_name(name: &str) -> String {
    let name = clean(name);
    format!("Type the name to complete the sprint for good: {name}")
}

/// What the user has to know before the sprint ends, one paragraph per line.
pub(super) fn report(report: &SprintReport, note: Option<&str>) -> Vec<String> {
    let SprintReport {
        sprint,
        done,
        open,
        elsewhere,
        sub_tasks,
        blocking,
    } = report;
    let name = clean(&sprint.name);
    let mut text: Vec<String> = Vec::new();
    if let Some(note) = note {
        text.extend([clean(note), String::new()]);
    }
    let stories = |count: usize| match count {
        1 => "1 story".to_string(),
        many => format!("{many} stories"),
    };
    let unfinished = open.len() + elsewhere.len();
    text.push(format!(
        "{name} has {} that {} done, and {unfinished} not done.",
        stories(*done),
        if *done == 1 { "is" } else { "are" },
    ));
    let mut part = |title: String, items: &[SprintItem]| {
        if !items.is_empty() {
            text.extend([String::new(), title]);
            text.extend(items.iter().map(item));
        }
    };
    part("Still open:".into(), open);
    part(
        "Still open, but not on this board. They go to the backlogs of their own boards:".into(),
        elsewhere,
    );
    part(
        "Open sub-tasks that go with their stories:".into(),
        sub_tasks,
    );
    part(
        "Open sub-tasks of stories that are done. Finish them first:".into(),
        blocking,
    );
    text.push(String::new());
    if blocking.is_empty() {
        text.push(format!(
            "Go on with completing {name}? Nothing changes before you type its name."
        ));
    } else {
        text.push(format!("{name} can't end like this. Look at it again?"));
    }
    text
}

fn item(item: &SprintItem) -> String {
    let of = item.sub_task_of.as_ref();
    let of = of.map(|story| format!(" (of {})", clean(&story.0)));
    let (key, title) = (clean(&item.key.0), clean(&item.title));
    format!("{key} {title}{}", of.unwrap_or_default())
}

/// The name of the last sprint with its number raised, or nothing if it has none.
pub(super) fn next_name(sprints: &[Sprint]) -> String {
    let last = sprints.iter().max_by_key(|sprint| sprint.id);
    let Some(name) = last.map(|sprint| clean(&sprint.name)) else {
        return String::new();
    };
    let start = name.trim_end_matches(|c: char| c.is_ascii_digit());
    let number = name[start.len()..].parse::<u64>().ok();
    let next = number.and_then(|number| number.checked_add(1));
    next.map_or(String::new(), |next| format!("{start}{next}"))
}
