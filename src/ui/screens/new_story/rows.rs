//! What a new story consists of, a row for each part.

use serde_json::Value;

use crate::domain::{
    Choice, ESTIMATE, EditPart, FormField, FormKind, Sprint, StoryForm, StoryInput, TEXT, TITLE,
};
use crate::ui::screens::prompt::input::Input;
use crate::ui::screens::sprint_name::{ACTIVE, BACKLOG, id_if_needed, short, with_id};
use crate::ui::text::clean;

/// The ID of the option for no value.
pub(super) const NONE: &str = "";
const WRONG_ESTIMATE: &str = "The estimate has to be a number, such as 3.";

#[derive(Debug, Clone, PartialEq)]
pub(super) enum Slot {
    Kind,
    Title,
    Text,
    Estimate,
    Sprint,
    Field(FormField),
}

#[derive(Debug)]
pub(super) enum Entry {
    Line(Input),
    Pick {
        options: Vec<Choice>,
        /// The ID of the picked option.
        picked: String,
        /// What to show for a value that is no option.
        other: String,
    },
    /// Written in the user's editor.
    Long(String),
}

#[derive(Debug)]
pub(super) struct Row {
    pub slot: Slot,
    pub entry: Entry,
    /// Until then, the value stays as it came.
    pub is_changed: bool,
    /// Why it can't be changed.
    pub locked: Option<String>,
    /// Whether something of the user waits in it although it is locked.
    pub is_held: bool,
}

impl Row {
    fn new(slot: Slot, entry: Entry) -> Self {
        Self {
            slot,
            entry,
            is_changed: false,
            locked: None,
            is_held: false,
        }
    }

    pub fn label(&self) -> String {
        match &self.slot {
            Slot::Kind => "Type".into(),
            Slot::Title => "Title".into(),
            Slot::Text => "Description".into(),
            Slot::Estimate => "Estimate".into(),
            Slot::Sprint => "Sprint".into(),
            Slot::Field(field) => clean(&field.name),
        }
    }

    /// Whether the user can only look at it in the browser.
    pub fn is_closed(&self) -> bool {
        let has_text = matches!(self.entry, Entry::Long(_)) && (self.is_held || self.is_changed);
        self.locked.is_some() && !has_text
    }

    pub fn is_required(&self) -> bool {
        match &self.slot {
            Slot::Title => true,
            Slot::Field(field) => field.is_required,
            _ => false,
        }
    }

    /// The input with what this row says. An error says what is wrong with it.
    pub fn fill(&self, input: StoryInput) -> Result<StoryInput, String> {
        if !self.is_changed {
            return Ok(input);
        }
        let typed = match &self.entry {
            Entry::Line(line) => line.text(),
            Entry::Pick { picked, .. } => picked,
            Entry::Long(text) => text,
        };
        Ok(match &self.slot {
            Slot::Kind => input,
            Slot::Title => StoryInput {
                title: typed.into(),
                ..input
            },
            Slot::Text => StoryInput {
                text: typed.into(),
                ..input
            },
            Slot::Estimate => StoryInput {
                estimate: estimate(typed)?,
                ..input
            },
            Slot::Sprint => StoryInput {
                sprint: typed.parse().ok(),
                ..input
            },
            Slot::Field(field) => {
                let value = field.value(typed)?.map(|value| (field.id.clone(), value));
                let others = input.fields.into_iter().filter(|(id, _)| *id != field.id);
                StoryInput {
                    fields: others.chain(value).collect(),
                    ..input
                }
            }
        })
    }

    /// The ID by which an edit knows its field.
    fn field_id(&self) -> Option<&str> {
        match &self.slot {
            Slot::Kind | Slot::Sprint => None,
            Slot::Title => Some(TITLE),
            Slot::Text => Some(TEXT),
            Slot::Estimate => Some(ESTIMATE),
            Slot::Field(field) => Some(&field.id),
        }
    }

    /// The ID of its field in Jira, `None` for the usual ones.
    pub fn long_field(&self) -> Option<&str> {
        match &self.slot {
            Slot::Field(field) => Some(&field.id),
            _ => None,
        }
    }

    /// What is wrong with it.
    pub fn problem(&self) -> Option<String> {
        self.fill(StoryInput::default()).err()
    }
}

fn estimate(typed: &str) -> Result<Option<f32>, String> {
    let typed = typed.trim().replace(',', ".");
    if typed.is_empty() {
        return Ok(None);
    }
    let number = typed.parse::<f32>().ok();
    let number = number.filter(|number| number.is_finite() && *number >= 0.0);
    number.map(Some).ok_or_else(|| WRONG_ESTIMATE.into())
}

/// The rows for a story that Jira has. Its work type and its sprint aren't
/// changed here.
pub(super) fn rows_to_edit(form: &StoryForm, input: &StoryInput, edit: &EditPart) -> Vec<Row> {
    let all = rows(form, input, &[]).into_iter();
    let shown = all.filter(|row| row.slot != Slot::Kind);
    let with_lock = shown.map(|row| {
        let id = row.field_id().unwrap_or_default();
        Row {
            locked: edit.locked.get(id).cloned(),
            is_held: edit.held_back.iter().any(|held| held == id),
            ..row
        }
    });
    with_lock.collect()
}

/// A row for each part that the form has. `sprints` is empty without sprints.
pub(super) fn rows(form: &StoryForm, input: &StoryInput, sprints: &[Sprint]) -> Vec<Row> {
    let kinds = form.kinds.iter().map(|kind| option(kind, kind));
    let kind = Entry::Pick {
        options: kinds.collect(),
        picked: input.kind.clone(),
        other: clean(&input.kind),
    };
    let mut rows = vec![
        Row::new(Slot::Kind, kind),
        Row::new(Slot::Title, line(&input.title)),
        Row::new(Slot::Text, Entry::Long(input.text.clone())),
    ];
    if form.has_estimate {
        let estimate = input.estimate.map(|points| points.to_string());
        rows.push(Row::new(
            Slot::Estimate,
            line(&estimate.unwrap_or_default()),
        ));
    }
    if !sprints.is_empty() || input.sprint.is_some() {
        rows.push(Row::new(Slot::Sprint, sprint(input.sprint, sprints)));
    }
    let fields = form.fields.iter().map(|field| {
        let entry = entry(field, input.fields.get(&field.id));
        Row::new(Slot::Field(field.clone()), entry)
    });
    rows.extend(fields);
    rows
}

fn sprint(picked: Option<u64>, sprints: &[Sprint]) -> Entry {
    let listed = sprints.iter().map(|sprint| {
        let name = short(&sprint.name);
        let text = if sprint.active {
            format!("{name} {ACTIVE}")
        } else {
            name
        };
        let id = id_if_needed(sprints, sprint.id, &sprint.name);
        option(&sprint.id.to_string(), &with_id(text, id.as_deref()))
    });
    Entry::Pick {
        options: [option(NONE, BACKLOG)].into_iter().chain(listed).collect(),
        picked: picked.map_or(NONE.into(), |id| id.to_string()),
        other: "A sprint that is over".into(),
    }
}

fn entry(field: &FormField, value: Option<&Value>) -> Entry {
    let shown = value.map(|value| field.shown(value)).unwrap_or_default();
    let Some(options) = field.options() else {
        return match field.kind {
            FormKind::LongText => Entry::Long(shown),
            _ => line(&shown),
        };
    };
    let id = value.map(|value| match &field.kind {
        FormKind::Person(_) => &value["accountId"],
        FormKind::Many(_) if value.as_array().is_some_and(|all| all.len() > 1) => &Value::Null,
        FormKind::Many(_) => &value[0]["id"],
        _ => &value["id"],
    });
    let none = (!field.is_required).then(|| option(NONE, "Nothing"));
    Entry::Pick {
        options: none.into_iter().chain(options.iter().cloned()).collect(),
        picked: id.and_then(Value::as_str).unwrap_or(NONE).into(),
        other: clean(&shown),
    }
}

fn option(id: &str, label: &str) -> Choice {
    Choice {
        via: id.into(),
        label: label.into(),
    }
}

fn line(text: &str) -> Entry {
    let mut input = Input::default();
    input.set(text.into());
    Entry::Line(input)
}
