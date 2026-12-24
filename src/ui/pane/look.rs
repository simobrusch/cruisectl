//! Draws rows of a program. Each cell gets its place from the width that the
//! engine told, and nothing is drawn outside of the area.

use std::borrow::Cow;
use std::num::NonZeroU16;

use ratatui::buffer::{Buffer, CellDiffOption, CellWidth};
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::Span;

use crate::terminal::Row;
use crate::ui::text::fit;
use crate::ui::theme::Theme;

/// Chooses the look of an emoji, which many terminals draw in two columns.
const EMOJI_LOOK: char = '\u{fe0f}';
/// Fewer columns say nothing.
const LEAST: usize = 3;

/// Draws a row into the first line of the area, from the column `first` on.
/// `extra` is what lies over a column of the row, such as the selection.
pub fn draw_row(
    buffer: &mut Buffer,
    area: Rect,
    row: &Row,
    first: u16,
    theme: Theme,
    extra: impl Fn(u16) -> Option<Style>,
) {
    let area = area.intersection(buffer.area);
    if area.is_empty() {
        return;
    }
    let mut column = 0;
    for run in &row.runs {
        let style = theme.of_program(run.style);
        for (text, width) in run.cells() {
            let end = column + width;
            let start = std::mem::replace(&mut column, end);
            if end <= first {
                continue;
            }
            let x = start.saturating_sub(first);
            if x >= area.width {
                return;
            }
            let shown = (end - first - x).min(area.width - x);
            // A wide character that doesn't fit is left out, at both ends.
            let text = if shown == width {
                checked(text, width)
            } else {
                " ".into()
            };
            let style = extra(start).map_or(style, |extra| style.patch(extra));
            put(buffer, (area.x + x, area.y), &text, shown, style);
        }
    }
    // A selection also shows where nothing stands.
    for x in column.saturating_sub(first)..area.width {
        if let Some(style) = extra(first + x) {
            put(buffer, (area.x + x, area.y), " ", 1, style);
        }
    }
}

fn put(buffer: &mut Buffer, (x, y): (u16, u16), text: &str, width: u16, style: Style) {
    let Some(cell) = buffer.cell_mut((x, y)) else {
        return;
    };
    cell.reset();
    cell.set_symbol(text).set_style(style);
    if let Some(forced) = NonZeroU16::new(width).filter(|x| x.get() != cell.cell_width()) {
        cell.set_diff_option(CellDiffOption::ForcedWidth(forced));
    }
    if width == 2
        && let Some(second) = buffer.cell_mut((x + 1, y))
    {
        second.reset();
        second.set_style(style);
    }
}

/// What may go to the terminal for a cell of this width. The engine has checked
/// it, but this is the last place before the terminal of the user.
fn checked(text: &str, width: u16) -> Cow<'_, str> {
    if text.is_empty() || text.chars().any(char::is_control) {
        return " ".into();
    }
    if width == 1 && text.contains(EMOJI_LOOK) {
        return text.replace(EMOJI_LOOK, "").into();
    }
    text.into()
}

/// A line of our own above the program: parts with a rule between and behind
/// them. What doesn't fit is cut at the end.
pub fn draw_head(buffer: &mut Buffer, area: Rect, theme: Theme, parts: Vec<Span<'_>>) {
    let area = area.intersection(buffer.area);
    let rule = "─".repeat(usize::from(area.width));
    buffer.set_stringn(area.x, area.y, rule, area.width.into(), theme.dim());
    let mut x = area.x + 1;
    for part in parts {
        // For the text with a space at both ends.
        let room = usize::from(area.right().saturating_sub(x)).saturating_sub(2);
        if room < LEAST {
            return;
        }
        let text = format!(" {} ", fit(&part.content, room));
        (x, _) = buffer.set_stringn(x, area.y, text, room + 2, part.style);
        x += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terminal::{Screen, Size};

    /// The first row that this output leaves on a screen.
    fn row(output: &str) -> Row {
        let size = Size {
            columns: 80,
            rows: 4,
        };
        let mut screen = Screen::new(size, 0);
        screen.feed(output.as_bytes());
        screen.view().rows.swap_remove(0)
    }

    fn drawn(row: &Row, area: Rect) -> Buffer {
        let mut buffer = Buffer::filled(Rect::new(0, 0, 10, 3), ratatui::buffer::Cell::new("·"));
        draw_row(&mut buffer, area, row, 0, Theme::default(), |_| None);
        buffer
    }

    fn line(buffer: &Buffer, y: u16) -> String {
        (0..buffer.area.width)
            .map(|x| buffer[(x, y)].symbol())
            .collect()
    }

    #[test]
    fn a_long_row_never_leaves_its_area() {
        let buffer = drawn(&row("abcdefghijklmn"), Rect::new(3, 1, 4, 1));

        assert_eq!(line(&buffer, 0), "··········");
        assert_eq!(line(&buffer, 1), "···abcd···");
        assert_eq!(line(&buffer, 2), "··········");
        // Nor the window, whatever the caller says.
        drawn(&row("abcdefghijklmn"), Rect::new(8, 2, 40, 9));
    }

    #[test]
    fn a_wide_character_without_room_is_left_out() {
        let buffer = drawn(&row("ab日本"), Rect::new(0, 0, 5, 1));

        assert_eq!(buffer[(2, 0)].symbol(), "日");
        assert_eq!(buffer[(4, 0)].symbol(), " ");
        assert_eq!(buffer[(5, 0)].symbol(), "·");
    }

    /// Terminals disagree about these, so what is behind them gets a place of its
    /// own.
    #[test]
    fn what_follows_an_emoji_stays_in_its_column() {
        // A family, a thumb with a skin tone, a flag and a red heart.
        let family = "\u{1f468}\u{200d}\u{1f469}";
        for (text, width) in [
            (family, 4),
            ("\u{1f44d}\u{1f3fd}", 4),
            ("\u{2764}\u{fe0f}", 1),
        ] {
            let row = row(&format!("{text}x"));
            assert_eq!(row.width(), width + 1, "{text:?}");
            let buffer = drawn(&row, Rect::new(0, 0, 10, 1));
            assert_eq!(buffer[(width, 0)].symbol(), "x", "{text:?}");

            // What goes to the terminal: each cell once, none twice.
            let diff = Buffer::empty(buffer.area).diff(&buffer);
            let columns = diff.iter().filter(|(_, y, _)| *y == 0).map(|(x, ..)| *x);
            let columns: Vec<u16> = columns.collect();
            assert!(columns.is_sorted_by(|a, b| a < b), "{text:?}: {columns:?}");
            assert!(columns.contains(&width), "{text:?}: {columns:?}");
        }
    }

    /// Else the next cells would be written in the wrong place.
    #[test]
    fn the_width_of_the_engine_counts() {
        // It asks for its plain look, so by itself it counts as one column.
        let text = "\u{26a1}\u{fe0e}";
        assert_eq!(ratatui::buffer::Cell::new(text).cell_width(), 1);
        let row = row(text);
        assert_eq!(row.width(), 2);

        let buffer = drawn(&row, Rect::new(0, 0, 10, 1));

        assert_eq!(buffer[(0, 0)].symbol(), text);
        assert_eq!(buffer[(0, 0)].cell_width(), 2);
    }

    #[test]
    fn control_characters_never_reach_the_terminal() {
        assert_eq!(checked("\u{1b}", 1), " ");
        assert_eq!(checked("a\u{9b}", 1), " ");
        assert_eq!(checked("e\u{301}", 1), "e\u{301}");
    }

    #[test]
    fn the_head_is_cut_where_the_window_ends() {
        let mut buffer = Buffer::empty(Rect::new(0, 0, 24, 1));
        let parts = vec![Span::raw("TYPING"), Span::raw("a shell with a long name")];
        draw_head(&mut buffer, Rect::new(0, 0, 24, 1), Theme::default(), parts);

        assert_eq!(line(&buffer, 0), "─ TYPING ─ a shell wit… ");
    }
}
