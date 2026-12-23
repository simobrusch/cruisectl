//! An address for the user to copy, where no browser can be started.

use ratatui::Frame;
use ratatui::layout::{Constraint, Rect};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, Paragraph};

use super::frame::{Hint, draw_hint};
use crate::ui::text::{clean, wrap};
use crate::ui::theme::Theme;

const TITLE: &str = "No browser could be started";
const WHAT_TO_DO: &str = "Copy the address and open it yourself:";
/// Rows for both borders, the text, the key and the blank lines.
const AROUND: u16 = 6;

#[derive(Debug)]
pub(super) struct Address(String);

impl Address {
    pub fn new(address: &str) -> Self {
        Self(clean(address))
    }

    /// As wide as `body` and without borders at the sides, so that a mouse
    /// selects nothing but the address.
    pub fn draw(&self, frame: &mut Frame, body: Rect, theme: Theme, waiting: usize) {
        let mut rows = wrap(&self.0, usize::from(body.width));
        rows.truncate(usize::from(body.height.saturating_sub(AROUND)));
        let close: Hint = ("Esc".into(), "Close");
        let mut lines = vec![Line::raw(WHAT_TO_DO), Line::default()];
        lines.extend(rows.into_iter().map(Line::raw));
        lines.push(Line::default());
        lines.push(Line::from_iter(draw_hint(&close, theme)));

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
        frame.render_widget(Clear, area);
        frame.render_widget(Paragraph::new(lines).block(block), area);
    }
}
