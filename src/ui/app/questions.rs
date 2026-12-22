//! Questions that need a yes or a no.

use std::cell::Cell;

use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::{Constraint, Rect};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Clear, Padding, Paragraph};
use unicode_width::UnicodeWidthStr;

use super::frame::{Hint, draw_hint};
use crate::domain::Action;
use crate::ui::text::{clean, wrap};
use crate::ui::theme::Theme;

const NO_TEXT: &str = "This needs your OK. Go ahead?";
const WIDTH: u16 = 60;
/// Columns for the border and the padding.
const SIDES: u16 = 4;
/// Rows for the border, a blank line and the answers.
const AROUND: u16 = 4;

/// What a yes leads to.
#[derive(Debug)]
pub(super) enum Answer {
    /// Send this action again, confirmed.
    Act(u64, Action),
    Shutdown,
    Restart,
}

#[derive(Debug)]
pub(super) struct Question {
    /// Each paragraph starts on its own line.
    paragraphs: Vec<String>,
    pub yes: Answer,
    /// What to tell the user after a no.
    pub after_no: Option<&'static str>,
    /// The first visible row of the text.
    offset: usize,
    /// The last possible offset, or `None` before the first drawing.
    last_offset: Cell<Option<usize>>,
    /// Whether the end of the text was drawn.
    read: Cell<bool>,
}

impl Question {
    fn new(paragraphs: Vec<String>, yes: Answer) -> Self {
        Self {
            paragraphs,
            yes,
            after_no: None,
            offset: 0,
            last_offset: Cell::new(None),
            read: Cell::new(false),
        }
    }

    pub fn action(text: &str, id: u64, action: Action) -> Self {
        let paragraphs: Vec<_> = text.trim().lines().map(clean).collect();
        let blank = paragraphs.iter().all(|line| line.trim().is_empty());
        let paragraphs = if blank {
            vec![NO_TEXT.into()]
        } else {
            paragraphs
        };
        Self::new(paragraphs, Answer::Act(id, action))
    }

    pub fn shutdown(busy: usize) -> Self {
        let mut paragraphs = will_stop(busy);
        paragraphs.push("Stop the engine?".into());
        Self::new(paragraphs, Answer::Shutdown)
    }

    /// For an engine of another version, or with another protocol.
    pub fn restart(engine: &str, busy: usize) -> Self {
        let mine = env!("CARGO_PKG_VERSION");
        let difference = if engine == mine {
            format!("The engine is another build of {mine}.")
        } else {
            let engine = clean(engine);
            format!("The engine is version {engine}, but this is {mine}.")
        };
        let mut paragraphs = vec![difference];
        paragraphs.extend(will_stop(busy));
        paragraphs.push("Restart it?".into());
        Self {
            after_no: Some("Kept the engine. To restart it later, stop it with :shutdown."),
            ..Self::new(paragraphs, Answer::Restart)
        }
    }

    pub fn was_drawn(&self) -> bool {
        self.last_offset.get().is_some()
    }

    pub fn was_read(&self) -> bool {
        self.read.get()
    }

    pub fn scroll_down(&mut self) {
        let last = self.last_offset.get().unwrap_or(0);
        self.offset = (self.offset + 1).min(last);
    }

    pub fn scroll_up(&mut self) {
        // The window may have grown since the last key.
        let last = self.last_offset.get().unwrap_or(0);
        self.offset = self.offset.min(last).saturating_sub(1);
    }

    /// Draws a box in the middle of `body`. `waiting` more questions follow.
    pub fn draw(&self, frame: &mut Frame, body: Rect, theme: Theme, waiting: usize) {
        let rows = self.rows();
        let room = body.height - AROUND;
        let shown_rows = u16::try_from(rows.len()).map_or(room, |rows| rows.min(room));
        let visible = usize::from(shown_rows);
        let last = rows.len() - visible;
        let offset = self.offset.min(last);
        self.last_offset.set(Some(last));
        if offset == last {
            self.read.set(true);
        }
        let shown = rows.into_iter().skip(offset).take(visible);
        let mut lines: Vec<Line> = shown.map(Line::raw).collect();
        lines.push(Line::default());
        lines.push(self.answers(theme, last > 0));

        let height = Constraint::Length(body.height.min(AROUND + shown_rows));
        let area = body.centered(Constraint::Length(WIDTH), height);
        let title = match waiting {
            0 => " Please confirm ".to_string(),
            more => format!(" Please confirm ({more} more) "),
        };
        let block = Block::bordered()
            .title(Span::styled(title, theme.title()))
            .border_style(theme.warning())
            .padding(Padding::horizontal(1));
        clear_half_characters(frame.buffer_mut(), area);
        frame.render_widget(Clear, area);
        frame.render_widget(Paragraph::new(lines).block(block), area);
    }

    /// The text in rows that fit into the box, with its blank lines.
    fn rows(&self) -> Vec<String> {
        let rows = self.paragraphs.iter().flat_map(|paragraph| {
            let rows = wrap(paragraph, usize::from(WIDTH - SIDES));
            if rows.is_empty() {
                vec![String::new()]
            } else {
                rows
            }
        });
        rows.collect()
    }

    /// The keys that work now.
    fn answers(&self, theme: Theme, scrolls: bool) -> Line<'static> {
        let hints = [
            (self.was_read(), "y", "Yes"),
            (true, "n", "No"),
            (scrolls, "j", "Read on"),
            (scrolls, "k", "Back up"),
        ];
        let shown = hints.into_iter().filter(|(works, ..)| *works);
        let hint = |(_, key, what): (bool, &str, &'static str)| -> Hint { (key.into(), what) };
        shown.flat_map(|h| draw_hint(&hint(h), theme)).collect()
    }
}

fn will_stop(busy: usize) -> Vec<String> {
    match busy {
        0 => Vec::new(),
        1 => vec!["1 agent is working and will stop.".into()],
        _ => vec![format!("{busy} agents are working and will stop.")],
    }
}

/// Removes wide characters that would reach into the area from the left.
fn clear_half_characters(buffer: &mut Buffer, area: Rect) {
    let Some(x) = area.x.checked_sub(1) else {
        return;
    };
    for y in area.top()..area.bottom() {
        if let Some(cell) = buffer.cell_mut((x, y)).filter(|c| c.symbol().width() > 1) {
            cell.set_symbol(" ");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_box_never_covers_half_a_character() {
        let mut buffer = Buffer::with_lines(["a日本b"]);

        // The box starts in the middle of the first wide character.
        clear_half_characters(&mut buffer, Rect::new(2, 0, 3, 1));

        assert_eq!(buffer[(0, 0)].symbol(), "a");
        assert_eq!(buffer[(1, 0)].symbol(), " ");
        assert_eq!(buffer[(3, 0)].symbol(), "本");
    }
}
