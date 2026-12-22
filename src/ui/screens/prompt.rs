//! The line for typing a command or a filter.

mod input;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::Frame;
use ratatui::layout::{Position, Rect};
use ratatui::text::{Line, Span};

use crate::ui::command::complete;
use crate::ui::text::{fit, width};
use crate::ui::theme::Theme;
use input::Input;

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
            KeyCode::Backspace => self.edit(Input::delete_character),
            KeyCode::Left => self.input.move_left(),
            KeyCode::Right => self.input.move_right(),
            KeyCode::Up => self.recall(self.recalled.checked_sub(1)),
            KeyCode::Down => self.recall(Some(self.recalled + 1)),
            KeyCode::Tab => self.complete(),
            KeyCode::Char('w') if event.modifiers == KeyModifiers::CONTROL => {
                self.edit(Input::delete_word);
            }
            KeyCode::Char('u') if event.modifiers == KeyModifiers::CONTROL => {
                self.edit(Input::delete_to_start);
            }
            KeyCode::Char(c) => {
                if let Some(c) = typed_character(c, event.modifiers) {
                    self.insert(&c.to_string());
                }
            }
            _ => {}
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
    fn other_matches(&self) -> String {
        let mut matches = self.matches();
        // The list just fits without the short form of "quit".
        matches.retain(|name| *name != "q");
        if matches == [self.text()] {
            return String::new();
        }
        matches.join("  ")
    }

    /// A `note` takes the place of the matching commands.
    pub fn draw(&self, frame: &mut Frame, area: Rect, theme: Theme, note: Option<&str>) {
        if area.is_empty() {
            return;
        }
        let sign = match self.kind {
            Kind::Command => ":",
            Kind::Filter => "/",
        };
        let columns = usize::from(area.width);
        // One column for the sign and one for the cursor.
        let (before, after) = self.input.visible(columns.saturating_sub(2));
        let shown = format!("{before}{after}");
        let used = 1 + width(&shown);
        let mut spans = vec![Span::styled(sign, theme.key()), Span::raw(shown)];
        let beside = note.map_or_else(|| self.other_matches(), String::from);
        if !beside.is_empty() {
            let beside = fit(&format!("   {beside}"), columns.saturating_sub(used));
            spans.push(Span::styled(beside, theme.dim()));
        }
        frame.render_widget(Line::from(spans), area);
        let x = area.x + u16::try_from(1 + width(before)).unwrap_or(0);
        frame.set_cursor_position(Position::new(x, area.y));
    }
}

/// The character that was typed, or `None` for a shortcut such as `Ctrl+d`.
fn typed_character(c: char, modifiers: KeyModifiers) -> Option<char> {
    let ctrl = modifiers.contains(KeyModifiers::CONTROL);
    let alt = modifiers.contains(KeyModifiers::ALT);
    // Some terminals report AltGr as Ctrl+Alt.
    let alt_gr = ctrl && alt && !c.is_ascii_alphanumeric();
    if (ctrl || alt) && !alt_gr {
        return None;
    }
    if modifiers.contains(KeyModifiers::SHIFT) {
        return c.to_uppercase().next();
    }
    Some(c)
}
