//! The form for a new story, and for one that is edited. It knows what was typed
//! and says what a key asks for; the app talks to the engine and to the user's
//! editor.

mod draw;
mod rows;
mod similar;

pub(in crate::ui) use draw::draw_frame;

use std::cell::Cell;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use uuid::Uuid;

use crate::domain::{Snapshot, Sprint, StoryInput, StoryPage};
use crate::ui::app::List;
use rows::{Entry, Row, Slot, rows, rows_to_edit};

/// What a key asks for.
#[derive(Debug, PartialEq)]
pub(in crate::ui) enum Wish {
    Nothing,
    /// The text has changed.
    Keep,
    /// Another work type.
    Kind(String),
    /// Writes the text of this field in the user's editor, `None` for the
    /// description.
    Edit(Option<String>),
    Send,
    /// Opens the page of the story in Jira.
    Browse(String),
    Close,
    Drop,
    Restart,
}

#[derive(Debug)]
pub(in crate::ui) struct Form {
    pub id: Uuid,
    page: StoryPage,
    rows: Vec<Row>,
    focus: usize,
    /// The options of the row in focus, while they are open.
    picker: Option<List>,
    /// The row whose text is in the editor.
    edited: Option<usize>,
    /// What the engine says about the text.
    pub remarks: Vec<String>,
    /// Why the last thing didn't work.
    pub problem: Option<String>,
    similar: Vec<String>,
    /// Whether the engine is away, so that nothing can be saved.
    pub is_alone: bool,
    /// The first visible row.
    top: Cell<usize>,
}

impl Form {
    pub fn new(page: StoryPage, snapshot: Option<&Snapshot>) -> Self {
        let sprints: &[Sprint] = snapshot
            .filter(|s| s.board.has_sprints())
            .map_or(&[], |s| &s.sprints);
        let form = Self {
            id: page.id,
            rows: match &page.edit {
                Some(edit) => rows_to_edit(&page.form, &page.input, edit),
                None => rows(&page.form, &page.input, sprints),
            },
            // The title.
            focus: usize::from(page.edit.is_none()),
            picker: None,
            edited: None,
            remarks: Vec::new(),
            problem: page.form.refusal(),
            similar: Vec::new(),
            is_alone: false,
            top: Cell::new(0),
            page,
        };
        form.compared(snapshot)
    }

    /// The form of another work type, with what this one couldn't save.
    pub fn with_page(self, page: StoryPage, snapshot: Option<&Snapshot>) -> Self {
        let mut new = Self::new(page, snapshot);
        for old in self.rows.into_iter().filter(|row| row.problem().is_some()) {
            if let Some(row) = new.rows.iter_mut().find(|row| row.slot == old.slot) {
                *row = old;
            }
        }
        Self { focus: 0, ..new }
    }

    fn compared(self, snapshot: Option<&Snapshot>) -> Self {
        let mut form = self;
        form.compare(snapshot);
        form
    }

    /// Looks for stories with a similar title.
    pub fn compare(&mut self, snapshot: Option<&Snapshot>) {
        if self.is_edit() {
            return;
        }
        let title = self.input().title;
        self.similar = snapshot.map_or(Vec::new(), |s| similar::similar(&title, s));
    }

    /// Whether Jira has this story already.
    pub fn is_edit(&self) -> bool {
        self.page.edit.is_some()
    }

    /// Whether an older change of the story can still arrive in Jira.
    pub fn may_arrive(&self) -> bool {
        self.page.edit.as_ref().is_some_and(|edit| edit.may_arrive)
    }

    /// What was typed. A row with a mistake counts as empty.
    pub fn input(&self) -> StoryInput {
        let input = self.page.input.clone();
        self.rows
            .iter()
            .fold(input, |input, row| row.fill(input.clone()).unwrap_or(input))
    }

    /// Why this can't be sent, and goes to the row where that is.
    pub fn objection(&mut self) -> Option<String> {
        if let Some(why) = self.page.form.refusal() {
            return Some(why);
        }
        let wrong = |(at, row): (usize, &Row)| Some((at, row.problem()?));
        let wrong = self.rows.iter().enumerate().find_map(wrong);
        let input = self.input();
        let is_empty = |row: &Row| match &row.slot {
            Slot::Title => input.title.trim().is_empty(),
            Slot::Field(field) => self
                .page
                .form
                .missing(&input.fields)
                .contains(&field.name.as_str()),
            _ => false,
        };
        let empty = self
            .rows
            .iter()
            // What a story of Jira lacks already is no reason not to change it.
            .position(|row| {
                (row.is_changed || !self.is_edit()) && row.is_required() && is_empty(row)
            });
        let empty = empty.map(|at| match &self.rows[at].slot {
            Slot::Title => (at, "The story needs a title.".to_string()),
            _ => {
                let (name, kind) = (self.rows[at].label(), &self.page.form.kind);
                let text = format!("Jira wants {name} for a {kind}. Fill it in first.");
                (at, text)
            }
        });
        let (at, why) = wrong.or(empty)?;
        self.focus = at;
        Some(why)
    }

    /// The first mistake in a row, whose text can't be kept.
    pub fn mistake(&self) -> Option<String> {
        self.rows.iter().find_map(Row::problem)
    }

    pub fn on_key(&mut self, event: KeyEvent) -> Wish {
        if self.picker.is_some() {
            return self.on_picker_key(event);
        }
        if event.modifiers == KeyModifiers::CONTROL {
            match event.code {
                KeyCode::Char('s') => return Wish::Send,
                KeyCode::Char('x') => return Wish::Drop,
                KeyCode::Char('r') if self.is_alone => return Wish::Restart,
                _ => {}
            }
        }
        let last = self.rows.len() - 1;
        match event.code {
            KeyCode::Esc => return Wish::Close,
            KeyCode::Tab | KeyCode::Down => self.focus = (self.focus + 1).min(last),
            KeyCode::BackTab | KeyCode::Up => self.focus = self.focus.saturating_sub(1),
            KeyCode::Enter => return self.enter(),
            _ => return self.on_typed(|line| line.on_key(event)),
        }
        Wish::Nothing
    }

    /// Opens what is in focus, or goes on to the next row.
    fn enter(&mut self) -> Wish {
        if self.rows[self.focus].is_closed() {
            let edit = self.page.edit.as_ref();
            return edit.map_or(Wish::Nothing, |edit| Wish::Browse(edit.url.clone()));
        }
        match &self.rows[self.focus].entry {
            Entry::Line(_) => {
                self.focus = (self.focus + 1).min(self.rows.len() - 1);
                Wish::Nothing
            }
            Entry::Long(_) => {
                self.edited = Some(self.focus);
                Wish::Edit(self.edited_field())
            }
            Entry::Pick {
                options, picked, ..
            } => {
                self.picker = List::new(options.clone());
                if let Some(list) = &mut self.picker {
                    list.select(picked);
                }
                Wish::Nothing
            }
        }
    }

    fn on_picker_key(&mut self, event: KeyEvent) -> Wish {
        if event.code == KeyCode::Esc {
            self.picker = None;
            return Wish::Nothing;
        }
        let Some(id) = self.picker.as_mut().and_then(|list| list.on_key(event)) else {
            return Wish::Nothing;
        };
        self.picker = None;
        let row = &mut self.rows[self.focus];
        let Entry::Pick { picked, .. } = &mut row.entry else {
            return Wish::Nothing;
        };
        if *picked == id {
            return Wish::Nothing;
        }
        if row.slot == Slot::Kind {
            return Wish::Kind(id);
        }
        *picked = id;
        row.is_changed = true;
        Wish::Keep
    }

    /// Changes the line in focus. The user has read about the last problem then.
    fn on_typed(
        &mut self,
        change: impl FnOnce(&mut crate::ui::screens::prompt::input::Input),
    ) -> Wish {
        let row = &mut self.rows[self.focus];
        let Entry::Line(line) = &mut row.entry else {
            return Wish::Nothing;
        };
        if row.locked.is_some() {
            return Wish::Nothing;
        }
        let before = line.text().to_string();
        change(line);
        if line.text() == before {
            return Wish::Nothing;
        }
        row.is_changed = true;
        self.problem = self.page.form.refusal();
        Wish::Keep
    }

    /// Into a line, or to the end of a long text.
    pub fn on_paste(&mut self, text: &str) -> Wish {
        if self.picker.is_some() {
            return Wish::Nothing;
        }
        let row = &mut self.rows[self.focus];
        if row.locked.is_some() {
            return Wish::Nothing;
        }
        if let Entry::Long(long) = &mut row.entry {
            long.push_str(&text.replace("\r\n", "\n").replace('\r', "\n"));
            row.is_changed = true;
            return Wish::Keep;
        }
        self.on_typed(|line| line.insert(text))
    }

    /// The ID of the field that is in the editor, `None` for the description.
    pub fn edited_field(&self) -> Option<String> {
        self.rows.get(self.edited?)?.long_field().map(String::from)
    }

    fn long_row(&self, field: Option<&str>) -> Option<usize> {
        let is_it = |row: &Row| matches!(row.entry, Entry::Long(_)) && row.long_field() == field;
        self.rows.iter().position(is_it)
    }

    /// Whether there is a place for a long text of this field. A locked one takes it
    /// too: it can't be sent, but it stays.
    pub fn has_text(&self, field: Option<&str>) -> bool {
        self.long_row(field).is_some()
    }

    /// Something that stays on the screen, unlike [`Form::problem`].
    pub fn tell(&mut self, note: Option<String>) {
        let is_new = |note: &String| !self.page.notes.contains(note);
        if let Some(note) = note.filter(is_new) {
            self.page.notes.insert(0, note);
        }
    }

    /// The text of this field from the editor.
    pub fn on_edited(&mut self, field: Option<&str>, text: String) -> Wish {
        let row = self.long_row(field).and_then(|at| self.rows.get_mut(at));
        let Some(row) = row else {
            return Wish::Nothing;
        };
        if matches!(&row.entry, Entry::Long(old) if *old == text) {
            return Wish::Nothing;
        }
        row.entry = Entry::Long(text);
        row.is_changed = true;
        Wish::Keep
    }

    /// A click on a row, `column` cells behind the start of its value. Opens
    /// what isn't typed here.
    pub fn on_click(&mut self, at: usize, limit: usize, column: usize) -> Wish {
        if self.picker.is_some() || at >= self.rows.len() {
            return Wish::Nothing;
        }
        let was_here = self.focus == at;
        self.focus = at;
        if self.rows[at].locked.is_some() && !was_here {
            // The first click shows why.
            return Wish::Nothing;
        }
        if self.rows[at].locked.is_none()
            && let Entry::Line(line) = &mut self.rows[at].entry
        {
            let text = line.text().to_string();
            line.point(&text, limit, column);
            return Wish::Nothing;
        }
        self.enter()
    }

    /// A click on an option. A second one picks it.
    pub fn on_choice(&mut self, id: &str, is_double: bool) -> Wish {
        let is_there = self.picker.as_mut().is_some_and(|list| list.select(id));
        if is_there && is_double {
            return self.on_picker_key(KeyCode::Enter.into());
        }
        Wish::Nothing
    }
}
