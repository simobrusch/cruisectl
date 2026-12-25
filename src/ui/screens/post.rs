//! The form for a comment or for logged time. It knows what was typed and says
//! what a key asks for; the app talks to the engine and to the user's editor.

mod area;
mod draw;

pub(in crate::ui) use self::area::Area;
pub(in crate::ui) use self::draw::title;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use uuid::Uuid;

use super::prompt::input::Input;
use crate::domain::{Audience, Person, PostInput, PostKind, PostPage};

/// The rows of time, before those of the text.
const SPENT: usize = 0;
const STARTED: usize = 1;
/// The number of the first row of the text.
const TEXT: usize = 2;
/// A name isn't longer than that.
const LONGEST_NAME: usize = 60;
/// More of them don't help to find one.
const MOST_NAMES: usize = 5;

/// What a key asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::ui) enum PostWish {
    Nothing,
    /// The text has changed.
    Keep,
    /// Writes the text in the user's editor.
    Edit,
    Send,
    Close,
    Drop,
    Restart,
}

#[derive(Debug)]
pub(in crate::ui) struct PostSheet {
    pub id: Uuid,
    page: PostPage,
    spent: Input,
    started: Input,
    text: Area,
    /// Whom the user picked. Only they are notified.
    people: Vec<Person>,
    /// [`SPENT`], [`STARTED`] or [`TEXT`].
    focus: usize,
    /// The name that the list offers.
    offered: Option<usize>,
    /// The user closed the list for the `@` at this byte.
    ignored: Option<usize>,
    /// Why the last thing didn't work.
    pub problem: Option<String>,
    /// Whether the engine is away, so that nothing can be saved.
    pub is_alone: bool,
}

/// What stands behind an `@` before the cursor, and who could be meant.
struct Names<'a> {
    start: usize,
    people: Vec<&'a Person>,
}

impl PostSheet {
    pub fn new(page: PostPage) -> Self {
        let line = |text: &str| {
            let mut line = Input::default();
            line.set(text.into());
            line
        };
        Self {
            id: page.id,
            spent: line(&page.input.spent),
            started: line(&page.input.started),
            text: Area::new(page.input.text.clone()),
            people: page.input.people.clone(),
            focus: if page.kind == PostKind::Time {
                SPENT
            } else {
                TEXT
            },
            offered: None,
            ignored: None,
            problem: None,
            is_alone: false,
            page,
        }
    }

    pub fn input(&self) -> PostInput {
        PostInput {
            text: self.text.text().into(),
            people: self.people.clone(),
            spent: self.spent.text().into(),
            started: self.started.text().into(),
        }
    }

    pub fn page(&self) -> &PostPage {
        &self.page
    }

    /// Jira has just said who will see it.
    pub fn now_seen_by(&mut self, audience: Option<Audience>) {
        self.page.form.audience = audience;
        self.page.form.knows_readers = true;
    }

    fn is_time(&self) -> bool {
        self.page.kind == PostKind::Time
    }

    pub fn on_key(&mut self, event: KeyEvent) -> PostWish {
        if event.modifiers == KeyModifiers::CONTROL {
            match event.code {
                KeyCode::Char('s') => return PostWish::Send,
                KeyCode::Char('e') => return PostWish::Edit,
                KeyCode::Char('x') => return PostWish::Drop,
                KeyCode::Char('r') if self.is_alone => return PostWish::Restart,
                _ => {}
            }
        }
        if let Some(wish) = self.on_name_key(event) {
            return wish;
        }
        match event.code {
            KeyCode::Esc => PostWish::Close,
            KeyCode::Tab | KeyCode::BackTab => {
                self.next_row(event.code == KeyCode::Tab);
                PostWish::Nothing
            }
            KeyCode::Enter | KeyCode::Down if self.focus != TEXT => {
                self.next_row(true);
                PostWish::Nothing
            }
            KeyCode::Up if self.focus != TEXT => {
                self.focus = self.focus.saturating_sub(1);
                PostWish::Nothing
            }
            KeyCode::Up if self.is_time() && self.text.place().row == 0 => {
                self.focus = STARTED;
                PostWish::Nothing
            }
            _ => self.change(|sheet| match sheet.focus {
                SPENT => sheet.spent.on_key(event),
                STARTED => sheet.started.on_key(event),
                _ => {
                    sheet.text.on_key(event);
                }
            }),
        }
    }

    fn next_row(&mut self, forward: bool) {
        if self.is_time() {
            let step = if forward { 1 } else { TEXT };
            self.focus = (self.focus + step) % (TEXT + 1);
        }
    }

    fn change(&mut self, change: impl FnOnce(&mut Self)) -> PostWish {
        let before = self.input();
        change(self);
        self.offered = None;
        if self.input() == before {
            return PostWish::Nothing;
        }
        self.problem = None;
        PostWish::Keep
    }

    /// Those whose name fits to what is typed behind the last `@`. `None` as long
    /// as nobody is meant.
    fn names(&self) -> Option<Names<'_>> {
        if self.focus != TEXT {
            return None;
        }
        let before = self.text.before_cursor();
        let start = before.rfind('@')?;
        let typed = &before[start + 1..];
        let is_word = before[..start].ends_with(char::is_alphanumeric);
        let is_name = !typed.contains('\n') && typed.len() <= LONGEST_NAME;
        if is_word || !is_name || self.ignored == Some(start) {
            return None;
        }
        let typed = typed.to_lowercase();
        let fits = |person: &&Person| {
            let name = person.name.to_lowercase();
            let mut words = name.split_whitespace();
            name.starts_with(&typed) || words.any(|word| word.starts_with(&typed))
        };
        let people = self.page.form.people.iter().filter(fits);
        let people: Vec<_> = people.take(MOST_NAMES).collect();
        // It is there already.
        let is_whole = self.people.iter().any(|x| x.name.to_lowercase() == typed);
        (!people.is_empty() && !is_whole).then_some(Names { start, people })
    }

    /// The list of names takes these keys while it is there.
    fn on_name_key(&mut self, event: KeyEvent) -> Option<PostWish> {
        let names = self.names()?;
        let (last, start) = (names.people.len() - 1, names.start);
        // Somebody who has typed a part of a name means the first one.
        let has_letters = self.text.before_cursor().len() > start + 1;
        let here = self.offered.or(has_letters.then_some(0));
        match event.code {
            KeyCode::Down => self.offered = Some(here.map_or(0, |at| (at + 1).min(last))),
            KeyCode::Up => self.offered = Some(here.unwrap_or(0).saturating_sub(1)),
            KeyCode::Esc => self.ignored = Some(start),
            KeyCode::Enter | KeyCode::Tab => {
                let person = names.people[here?].clone();
                return Some(self.pick(start, person));
            }
            _ => return None,
        }
        Some(PostWish::Nothing)
    }

    fn pick(&mut self, start: usize, person: Person) -> PostWish {
        self.change(|sheet| {
            let name = format!("@{} ", person.name);
            sheet.text.replace_from(start, &name);
            // The name alone can't say which of two people is meant.
            sheet.people.retain(|other| other.name != person.name);
            sheet.people.push(person);
        })
    }

    pub fn on_paste(&mut self, text: &str) -> PostWish {
        self.change(|sheet| match sheet.focus {
            SPENT => sheet.spent.insert(text),
            STARTED => sheet.started.insert(text),
            _ => sheet.text.insert(text),
        })
    }

    /// The text from the editor.
    pub fn on_edited(&mut self, text: String) -> PostWish {
        self.change(|sheet| {
            sheet.text = Area::new(text);
            sheet.focus = TEXT;
        })
    }

    /// A click on a row, `column` cells behind the start of its value.
    pub fn on_click(&mut self, row: usize, limit: usize, column: usize) {
        self.focus = row.min(TEXT);
        let line = match row {
            SPENT => &mut self.spent,
            STARTED => &mut self.started,
            _ => return self.text.point(row - TEXT, column),
        };
        let text = line.text().to_string();
        line.point(&text, limit, column);
    }

    /// A click on a name.
    pub fn on_choice(&mut self, id: &str) -> PostWish {
        let found = self.names().and_then(|names| {
            let person = names.people.into_iter().find(|person| person.id == id)?;
            Some((names.start, person.clone()))
        });
        found.map_or(PostWish::Nothing, |(start, person)| {
            self.pick(start, person)
        })
    }

    /// Something that stays on the screen, unlike [`PostSheet::problem`].
    pub fn tell(&mut self, note: Option<String>) {
        let notes = &mut self.page.form.notes;
        if let Some(note) = note.filter(|note| !notes.contains(note)) {
            notes.insert(0, note);
        }
    }
}
