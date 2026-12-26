//! A list of things to do, for whoever has a mouse and no key in mind.

use crossterm::event::{KeyCode, KeyEvent};
use jiff::Timestamp;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::text::Line;

use super::choices::list::List;
use super::hints::{Hint, place};
use super::questions::{AROUND, draw_box};
use super::shown::Shown;
use super::subject::Subject;
use crate::domain::Choice;
use crate::ui::hits::{Hits, Pane, Target};
use crate::ui::theme::Theme;

#[derive(Debug)]
pub(super) struct Menu {
    title: String,
    /// The ID of an entry is its number in `targets`.
    list: List,
    targets: Vec<Target>,
    /// What the entries are for.
    subject: Subject,
    shown: Shown,
}

/// What a key did to it.
pub(super) enum Picked {
    Nothing,
    Closed,
    Target(Target, Box<Subject>),
}

impl Menu {
    /// `None` without anything to do.
    pub fn new(
        title: impl Into<String>,
        entries: Vec<(String, Target)>,
        subject: Subject,
    ) -> Option<Self> {
        let (labels, targets): (Vec<_>, Vec<_>) = entries.into_iter().unzip();
        let options = labels.into_iter().enumerate().map(|(index, label)| Choice {
            via: index.to_string(),
            label,
        });
        let list = List::new(options.collect())?;
        Some(Self {
            title: title.into(),
            list,
            targets,
            subject,
            shown: Shown::default(),
        })
    }

    /// As with every box, nothing is picked in the first moment.
    pub fn on_key(&mut self, event: KeyEvent, now: Timestamp) -> Picked {
        if event.code == KeyCode::Esc {
            return Picked::Closed;
        }
        if !self.shown.takes_answers(now) {
            return Picked::Nothing;
        }
        let picked = self.list.on_key(event);
        let index = picked.and_then(|id| id.parse::<usize>().ok());
        let target = index.and_then(|index| self.targets.get(index));
        target.map_or(Picked::Nothing, |target| {
            Picked::Target(target.clone(), Box::new(self.subject.clone()))
        })
    }

    pub fn takes_answers(&self, now: Timestamp) -> bool {
        self.shown.takes_answers(now)
    }

    pub fn select(&mut self, id: &str) -> bool {
        self.list.select(id)
    }

    pub fn draw(&self, frame: &mut Frame, body: Rect, theme: Theme, now: Timestamp, hits: &Hits) {
        self.shown.note(now);
        let room = usize::from(body.height.saturating_sub(AROUND));
        let is_tight = self.targets.len() > room;
        // The empty row is worth more for an entry then.
        let room = room + usize::from(is_tight);
        let mut lines = self.list.lines(room, theme);
        let entries = lines.len();
        let mut hints = self.list.hints();
        hints.push(Hint::new("Esc", "Close", Target::key(KeyCode::Esc)));
        if !is_tight {
            lines.push(Line::default());
        }
        lines.push(hints.iter().flat_map(|hint| hint.draw(theme)).collect());
        let last = lines.len() - 1;
        let foot = self.list.position();
        let inside = draw_box(frame, body, theme, &self.title, &foot, lines);
        hits.add(inside, Target::Pane(Pane::Dialog));
        self.list.place(hits, inside.rows().take(entries));
        if let Some(row) = inside.rows().nth(last) {
            place(hits, row, &hints);
        }
    }
}
