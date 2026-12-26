//! How wide a text is in the terminal. Characters are never cut in half.

use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

const CUT: &str = "…";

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

/// The longest start of the text that fits.
pub fn start(text: &str, limit: usize) -> &str {
    let mut used = 0;
    let end = text.grapheme_indices(true).find_map(|(index, grapheme)| {
        used += grapheme.width();
        (used > limit).then_some(index)
    });
    &text[..end.unwrap_or(text.len())]
}
