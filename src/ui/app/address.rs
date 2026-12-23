//! An address for the user to copy, where no browser can be started.

use crossterm::event::KeyCode;
use jiff::Timestamp;
use ratatui::Frame;
use ratatui::layout::{Constraint, Rect};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, Paragraph};

use super::hints::{Hint, place};
use super::shown::Shown;
use crate::ui::hits::{Hits, Target};
use crate::ui::text::{clean, wrap};
use crate::ui::theme::Theme;

const TITLE: &str = "No browser could be started";
const WHAT_TO_DO: &str = "Copy the address and open it yourself:";
/// For terminals that send clicks to the program.
const WITH_MOUSE: &str = "Copy the address and open it yourself. Hold Shift to select it:";
/// Rows for both borders, the text, the key and the blank lines.
const AROUND: u16 = 6;

#[derive(Debug)]
pub(super) struct Address {
    text: String,
    what_to_do: &'static str,
    shown: Shown,
}

impl Address {
    /// `mouse` is whether the terminal needs help to select text.
    pub fn new(address: &str, mouse: bool) -> Self {
        Self {
            text: clean(address),
            what_to_do: if mouse { WITH_MOUSE } else { WHAT_TO_DO },
            shown: Shown::default(),
        }
    }

    pub fn takes_answers(&self, now: Timestamp) -> bool {
        self.shown.takes_answers(now)
    }

    /// As wide as `body` and without borders at the sides, so that a mouse
    /// selects nothing but the address.
    pub fn draw(
        &self,
        frame: &mut Frame,
        body: Rect,
        theme: Theme,
        now: Timestamp,
        waiting: usize,
        hits: &Hits,
    ) {
        self.shown.note(now);
        let mut rows = wrap(&self.text, usize::from(body.width));
        rows.truncate(usize::from(body.height.saturating_sub(AROUND)));
        let close = [Hint::new("Esc", "Close", Target::key(KeyCode::Esc))];
        let mut lines = vec![Line::raw(self.what_to_do), Line::default()];
        lines.extend(rows.into_iter().map(Line::raw));
        lines.push(Line::default());
        lines.push(close.iter().flat_map(|hint| hint.draw(theme)).collect());
        let last = lines.len() - 1;

        let title = match waiting {
            0 => format!("─ {TITLE} "),
            more => format!("─ {TITLE} ({more} more) "),
        };
        let height = u16::try_from(lines.len() + 2).unwrap_or(u16::MAX);
        let height = Constraint::Length(height.min(body.height));
        let area = body.centered(Constraint::Length(body.width), height);
        let block = Block::new()
            .borders(Borders::TOP | Borders::BOTTOM)
            .title(Span::styled(title, theme.title()))
            .border_style(theme.warning());
        if let Some(row) = block.inner(area).rows().nth(last) {
            place(hits, row, &close);
        }
        frame.render_widget(Clear, area);
        frame.render_widget(Paragraph::new(lines).block(block), area);
    }
}
