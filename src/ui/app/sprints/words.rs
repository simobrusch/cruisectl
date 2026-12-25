//! What the boxes about sprints say.

use crate::domain::{Sprint, SprintItem, SprintReport};
use crate::ui::screens::sprint_name::{id_if_needed, short, with_id};
use crate::ui::text::clean;

pub(super) const NEW_NAME: &str = "What is the new sprint called?";
pub(super) const GOAL: &str = "What is its goal? It can stay empty.";
pub(super) const LAST_DAY: &str = "What is its last day?";

/// A sprint, and its ID if the name alone doesn't say which one it is.
#[derive(Debug, Clone)]
pub(super) struct Named {
    /// In full.
    name: String,
    id: Option<String>,
}

impl Named {
    /// `sprints` are all of the board.
    pub fn new(id: u64, name: &str, sprints: &[Sprint]) -> Self {
        Self {
            name: clean(name),
            id: id_if_needed(sprints, id, name),
        }
    }

    pub fn needs_id(&self) -> bool {
        self.id.is_some()
    }

    /// For a list.
    pub fn entry(&self) -> String {
        with_id(short(&self.name), self.id.as_deref())
    }

    /// For a list or as a title.
    pub fn start(&self) -> String {
        format!("Start {}", self.entry())
    }

    /// The same for its end.
    pub fn complete(&self) -> String {
        format!("Complete {}", self.entry())
    }

    /// Within a sentence.
    pub fn in_text(&self) -> String {
        self.with_id_in_text(&short(&self.name))
    }

    fn in_full(&self) -> String {
        self.with_id_in_text(&self.name)
    }

    fn with_id_in_text(&self, name: &str) -> String {
        match &self.id {
            Some(id) => format!("{name} ({id})"),
            None => name.into(),
        }
    }

    /// What the user types to complete it. The name alone would fit another sprint
    /// just as well.
    pub fn to_type(&self) -> String {
        match &self.id {
            Some(id) => format!("{} {id}", self.name),
            None => self.name.clone(),
        }
    }

    /// The name in what was typed, for the engine, which knows the sprint by its ID.
    pub fn typed_name(&self, typed: &str) -> String {
        let words: Vec<&str> = typed.split_whitespace().collect();
        let typed = words.join(" ");
        let name = self.id.as_ref().and_then(|id| typed.strip_suffix(&**id));
        name.unwrap_or(&typed).trim_end().into()
    }
}

/// Only the name, where nobody chooses between sprints.
pub(super) fn named(name: &str) -> String {
    short(name)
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

/// Before a question that has only names.
pub(super) fn about(sprint: &Named) -> String {
    format!("This is about {}.", sprint.in_text())
}

pub(super) fn where_to(open: usize) -> String {
    match open {
        1 => "Where does the open story go?".into(),
        many => format!("Where do the {many} open stories go?"),
    }
}

pub(super) fn type_name(sprint: &Named) -> String {
    let what = if sprint.needs_id() {
        "the name and the ID"
    } else {
        "the name"
    };
    let answer = sprint.to_type();
    format!("Type {what} to complete the sprint for good: {answer}")
}

/// What the user has to know before the sprint ends, one paragraph per line.
pub(super) fn report(named: &Named, report: &SprintReport, note: Option<&str>) -> Vec<String> {
    let SprintReport {
        sprint: _,
        done,
        open,
        elsewhere,
        sub_tasks,
        blocking,
    } = report;
    let name = named.in_full();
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
