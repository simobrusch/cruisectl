//! Making text safe to draw, and making it fit.
//!
//! Everything that comes from outside goes through [`clean()`] before it is
//! drawn. Widths are terminal columns, and characters are never cut in half.

use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

pub use crate::clean::clean;
use crate::domain::BAR;

const CUT: &str = "…";

/// [`clean()`] for a text beside marks of ours in one line: without anything that
/// looks like the rules between them.
pub fn plain(text: &str) -> String {
    let is_rule = |c| {
        matches!(c, '\u{2012}'..='\u{2015}' | '\u{2212}' | '\u{23af}'..='\u{23bd}'
            | '\u{2500}'..='\u{257f}' | '\u{25ac}' | '\u{2e3a}' | '\u{2e3b}')
    };
    clean(text).replace(is_rule, "-")
}

/// How many columns the text takes.
pub fn width(text: &str) -> usize {
    text.graphemes(true).map(UnicodeWidthStr::width).sum()
}

/// The text in at most `limit` columns, ending with `…` if it was cut.
pub fn fit(text: &str, limit: usize) -> String {
    if width(text) <= limit {
        return text.to_string();
    }
    match limit.checked_sub(width(CUT)) {
        Some(room) => format!("{}{CUT}", start(text, room)),
        None => String::new(),
    }
}

/// The text in exactly `columns` columns, cut or filled up with spaces.
pub fn pad(text: &str, columns: usize) -> String {
    let fitted = fit(text, columns);
    let missing = columns.saturating_sub(width(&fitted));
    fitted + &" ".repeat(missing)
}

/// The text broken between words into lines of at most `limit` columns.
pub fn wrap(text: &str, limit: usize) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    if limit == 0 {
        return lines;
    }
    for word in text.split_whitespace() {
        match lines.last_mut() {
            Some(line) if width(line) + 1 + width(word) <= limit => {
                line.push(' ');
                line.push_str(word);
            }
            _ => lines.extend(pieces(word, limit)),
        }
    }
    lines
}

/// A line of a file in rows of at most `limit` columns. All of its spaces stay.
pub fn chop(line: &str, limit: usize) -> Vec<String> {
    if limit == 0 {
        return Vec::new();
    }
    pieces(line, limit)
}

/// At most so many rows, with a mark if there are more.
pub fn cut_rows(mut rows: Vec<String>, most: usize, columns: usize) -> Vec<String> {
    if rows.len() > most {
        rows.truncate(most);
        if let Some(last) = rows.last_mut() {
            *last = fit(last, columns.saturating_sub(2)) + " …";
        }
    }
    rows
}

/// The same as [`wrap`] for a line that may be of a text behind a bar. Each row has it then.
pub fn wrap_quoted(line: &str, limit: usize) -> Vec<String> {
    let Some(text) = line.strip_prefix(BAR) else {
        return wrap(line, limit);
    };
    let rows = wrap(text, limit.saturating_sub(width(BAR)));
    if rows.is_empty() {
        return vec![BAR.into()];
    }
    rows.into_iter().map(|row| format!("{BAR}{row}")).collect()
}

/// The longest start of the text that fits.
fn start(text: &str, limit: usize) -> &str {
    let mut used = 0;
    let end = text.grapheme_indices(true).find_map(|(index, grapheme)| {
        used += grapheme.width();
        (used > limit).then_some(index)
    });
    &text[..end.unwrap_or(text.len())]
}

/// A word in pieces that fit.
fn pieces(word: &str, limit: usize) -> Vec<String> {
    let mut pieces = Vec::new();
    let mut rest = word;
    while let Some(first) = rest.graphemes(true).next() {
        let piece = start(rest, limit);
        // A single character can be wider than the line.
        let (shown, taken) = if piece.is_empty() {
            (fit(first, limit), first.len())
        } else {
            (piece.to_string(), piece.len())
        };
        pieces.push(shown);
        rest = &rest[taken..];
    }
    pieces
}

#[cfg(test)]
mod tests;
