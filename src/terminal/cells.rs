//! Reads the cells of the emulator.

use alacritty_terminal::term::cell::{Cell as RawCell, Flags};
use alacritty_terminal::term::color::Colors as RawColors;
use alacritty_terminal::vte::ansi::{Color as RawColor, NamedColor};
use unicode_width::UnicodeWidthChar;

use super::answers::Rgb;
use super::links::Links;
use super::rows::{Cell, Color, Marks, Row, Style, Underline};
use crate::clean::clean;

const MARKS: [(Flags, Marks); 6] = [
    (Flags::BOLD, Marks::BOLD),
    (Flags::DIM, Marks::DIM),
    (Flags::ITALIC, Marks::ITALIC),
    (Flags::INVERSE, Marks::REVERSE),
    (Flags::HIDDEN, Marks::HIDDEN),
    (Flags::STRIKEOUT, Marks::STRUCK),
];
const UNDERLINES: [(Flags, Underline); 5] = [
    (Flags::UNDERLINE, Underline::Single),
    (Flags::DOUBLE_UNDERLINE, Underline::Double),
    (Flags::UNDERCURL, Underline::Curly),
    (Flags::DOTTED_UNDERLINE, Underline::Dotted),
    (Flags::DASHED_UNDERLINE, Underline::Dashed),
];

/// The widths always add up to the number of cells. Half a wide character,
/// whose other half was overwritten, is a blank.
pub(super) fn read_row(cells: &[RawCell], colors: &RawColors, links: &Links) -> Row {
    let mut row = Row::default();
    let mut rest = started(cells, colors);
    let mut last: Option<(&RawCell, Style)> = None;
    while let [cell, after @ ..] = rest {
        let is_wide = is_wide(cell, after);
        let next = if is_wide { &after[1..] } else { after };
        let character = shown(cell, after);
        // Most cells look like the one before, so this is worth a check.
        let style = match last {
            Some((before, style)) if looks_same(before, cell) => style,
            _ => style(cell, colors),
        };
        last = Some((cell, style));
        let accents = match cell.zerowidth() {
            Some(accents) if character == cell.c && !accents.is_empty() => {
                let next = next
                    .split_first()
                    .map_or(' ', |(cell, after)| shown(cell, after));
                shown_accents(character, accents, next)
            }
            _ => String::new(),
        };
        let link = cell.hyperlink().and_then(|link| link.uri().parse().ok());
        row.push(&Cell {
            character,
            accents: &accents,
            width: if is_wide { 2 } else { 1 },
            style,
            link: link.filter(|number| links.address(*number).is_some()),
        });
        rest = next;
    }
    row.wraps = cells
        .last()
        .is_some_and(|cell| cell.flags.contains(Flags::WRAPLINE));
    row.trimmed()
}

/// Whether a joiner or the like is useful depends on both sides, and these can
/// change after it was written.
fn shown_accents(character: char, accents: &[char], next: char) -> String {
    let mut text = String::from(character);
    text.extend(accents);
    text.push(next);
    let text = clean(&text);
    let accents = text.strip_prefix(character);
    let accents = accents.and_then(|text| text.strip_suffix(next));
    accents.unwrap_or_default().to_owned()
}

/// Leaves out what was never written to at the end of the row.
fn started<'a>(cells: &'a [RawCell], colors: &RawColors) -> &'a [RawCell] {
    if colors[NamedColor::Background].is_some() || colors[NamedColor::Foreground].is_some() {
        return cells;
    }
    let blank = RawCell::default();
    let end = cells.iter().rposition(|cell| *cell != blank);
    &cells[..end.map_or(0, |last| last + 1)]
}

/// Half of a wide character is a blank.
fn shown(cell: &RawCell, after: &[RawCell]) -> char {
    if is_narrow(cell.c) || is_wide(cell, after) {
        cell.c
    } else {
        ' '
    }
}

fn is_narrow(character: char) -> bool {
    matches!(character, ' '..='~') || character.width() == Some(1)
}

fn is_wide(cell: &RawCell, after: &[RawCell]) -> bool {
    cell.flags.contains(Flags::WIDE_CHAR)
        && cell.c.width() == Some(2)
        && matches!(after, [next, ..] if next.flags.contains(Flags::WIDE_CHAR_SPACER))
}

fn looks_same(one: &RawCell, other: &RawCell) -> bool {
    one.extra.is_none()
        && other.extra.is_none()
        && (one.fg, one.bg, one.flags) == (other.fg, other.bg, other.flags)
}

fn style(cell: &RawCell, colors: &RawColors) -> Style {
    let mut style = Style {
        foreground: color(cell.fg, colors),
        background: color(cell.bg, colors),
        underline_color: cell
            .underline_color()
            .map_or(Color::Default, |raw| color(raw, colors)),
        ..Style::default()
    };
    if cell.flags.is_empty() {
        return style;
    }
    for (_, mark) in MARKS.iter().filter(|(flag, _)| cell.flags.contains(*flag)) {
        style.marks = style.marks.with(*mark);
    }
    let underline = UNDERLINES
        .iter()
        .find(|(flag, _)| cell.flags.contains(*flag));
    style.underline = underline.map_or(Underline::None, |(_, underline)| *underline);
    style
}

/// A program may give the numbers, and the default, a color of its own.
fn color(raw: RawColor, colors: &RawColors) -> Color {
    let (changed, otherwise) = match raw {
        RawColor::Spec(rgb) => (Some(rgb), Color::Default),
        RawColor::Indexed(index) => (colors[usize::from(index)], Color::Indexed(index)),
        RawColor::Named(name) => (colors[name], named(name)),
    };
    changed.map_or(otherwise, |rgb| Color::Rgb(Rgb(rgb.r, rgb.g, rgb.b)))
}

/// The first 16 colors have names. All other names mean a default.
fn named(name: NamedColor) -> Color {
    match u8::try_from(name as usize) {
        Ok(index) => Color::Indexed(index),
        Err(_) => Color::Default,
    }
}
