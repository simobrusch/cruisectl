//! The line for typing a command or a filter.

pub(in crate::ui) mod input;

use crossterm::event::{KeyCode, KeyEvent};
use ratatui::Frame;
use ratatui::layout::{Position, Rect};
use ratatui::text::{Line, Span};

use crate::ui::command::complete;
use crate::ui::hits::{Hits, Target};
use crate::ui::text::{fit, width};
use crate::ui::theme::Theme;
use input::Input;

/// The gap between two commands beside the text.
const BETWEEN: &str = " ";
/// Before the first one. With more, the whole list would need more than 80 columns.
const BEFORE: &str = "  ";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Command,
    Filter,
}

/// What a key did to the prompt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Typed {
    /// It is still open, and the text may have changed.
    Changed,
    Submitted,
    Cancelled,
}

#[derive(Debug)]
pub struct Prompt {
    pub kind: Kind,
    /// Whether a click wrote a part of the text or runs it.
    pub is_clicked: bool,
    input: Input,
    completion: Option<Completion>,
    /// Earlier texts of this kind, oldest first, and then the one that is
    /// typed now.
    history: Vec<String>,
    /// The one that is shown.
    recalled: usize,
}

/// Where `Tab` is in the list of matching commands.
#[derive(Debug)]
struct Completion {
    /// What was typed before the first `Tab`.
    typed: String,
    index: usize,
}

impl Prompt {
    pub fn new(kind: Kind, history: &[String]) -> Self {
        Self {
            kind,
            is_clicked: false,
            input: Input::default(),
            completion: None,
            history: [history, &[String::new()]].concat(),
            recalled: history.len(),
        }
    }

    pub fn text(&self) -> &str {
        self.input.text()
    }

    /// Every character is text here, whatever it is bound to elsewhere.
    pub fn on_key(&mut self, event: KeyEvent) -> Typed {
        match event.code {
            KeyCode::Enter => return Typed::Submitted,
            KeyCode::Esc => return Typed::Cancelled,
            KeyCode::Backspace if self.text().is_empty() => return Typed::Cancelled,
            KeyCode::Left => self.input.move_left(),
            KeyCode::Right => self.input.move_right(),
            KeyCode::Up => self.recall(self.recalled.checked_sub(1)),
            KeyCode::Down => self.recall(Some(self.recalled + 1)),
            KeyCode::Tab => self.complete(),
            _ => self.edit(|input| input.on_key(event)),
        }
        Typed::Changed
    }

    /// Adds text at the cursor, in one line.
    pub fn insert(&mut self, text: &str) {
        self.edit(|input| input.insert(text));
    }

    fn edit(&mut self, change: impl FnOnce(&mut Input)) {
        change(&mut self.input);
        self.completion = None;
    }

    /// Shows an earlier text, or what was typed before going back.
    fn recall(&mut self, index: Option<usize>) {
        let Some(index) = index.filter(|index| *index < self.history.len()) else {
            return;
        };
        let last = self.history.len() - 1;
        if self.recalled == last {
            self.history[last] = self.text().into();
        }
        self.recalled = index;
        let text = self.history[index].clone();
        self.edit(|input| input.set(text));
    }

    fn complete(&mut self) {
        let matches = self.matches();
        let index = match &self.completion {
            Some(completion) => completion.index + 1,
            None => 0,
        };
        let index = if index < matches.len() { index } else { 0 };
        let Some(name) = matches.get(index) else {
            return;
        };
        let typed = self.typed().to_string();
        self.input.set(name.to_string());
        self.completion = Some(Completion { typed, index });
    }

    /// Takes a command from the list beside the text.
    pub fn fill_in(&mut self, name: &str) {
        self.edit(|input| input.set(name.into()));
    }

    /// Puts the cursor into the text at a visible column.
    pub fn point(&mut self, text: &str, limit: usize, column: usize) {
        self.input.point(text, limit, column);
    }

    fn typed(&self) -> &str {
        let completion = self.completion.as_ref();
        completion.map_or(self.text(), |completion| &completion.typed)
    }

    fn matches(&self) -> Vec<&'static str> {
        match self.kind {
            Kind::Command => complete(self.typed()),
            Kind::Filter => Vec::new(),
        }
    }

    /// The matching commands, unless the only one is already there.
    fn other_matches(&self) -> Vec<&'static str> {
        let mut matches = self.matches();
        // The whole list just fits with the short form of "quit" alone and without
        // the help, whose key is always at the top.
        let hidden: &[&str] = if self.text().is_empty() {
            &["help", "quit"]
        } else {
            &["q"]
        };
        matches.retain(|name| !hidden.contains(name));
        if matches == [self.text()] {
            return Vec::new();
        }
        matches
    }

    /// A `note` takes the place of the matching commands. Without `hits`,
    /// nothing can be clicked.
    pub fn draw(
        &self,
        frame: &mut Frame,
        area: Rect,
        theme: Theme,
        note: Option<&str>,
        hits: Option<&Hits>,
    ) {
        if area.is_empty() {
            return;
        }
        let sign = match self.kind {
            Kind::Command => ":",
            Kind::Filter => "/",
        };
        let columns = usize::from(area.width);
        // One column for the sign and one for the cursor.
        let limit = columns.saturating_sub(2);
        let (before, after) = self.input.visible(limit);
        let shown = format!("{before}{after}");
        let used = 1 + width(&shown);
        let mut spans = vec![Span::styled(sign, theme.key()), Span::raw(shown)];
        let matches = note.map_or_else(|| self.other_matches(), |_| Vec::new());
        let beside = note.map_or_else(|| matches.join(BETWEEN), String::from);
        if let Some(hits) = hits {
            self.place(hits, area, (used, limit), &matches);
        }
        if !beside.is_empty() {
            let beside = fit(&format!("{BEFORE}{beside}"), columns.saturating_sub(used));
            spans.push(Span::styled(beside, theme.dim()));
        }
        frame.render_widget(Line::from(spans), area);
        let x = area.x + u16::try_from(1 + width(before)).unwrap_or(0);
        frame.set_cursor_position(Position::new(x, area.y));
    }

    /// Makes the commands clickable, and the text with everything behind it.
    /// `used` are the columns of the sign and the text.
    fn place(
        &self,
        hits: &Hits,
        area: Rect,
        (used, limit): (usize, usize),
        matches: &[&'static str],
    ) {
        let text = Target::Input {
            text: self.text().into(),
            limit,
        };
        hits.add_row(area, [(1, None), (usize::from(area.width), Some(text))]);
        let mut parts = vec![(used + BEFORE.len(), None)];
        for name in matches {
            let name_part = (width(name), Some(Target::Completion(name)));
            parts.extend([name_part, (BETWEEN.len(), None)]);
        }
        hits.add_row(area, parts);
    }
}
