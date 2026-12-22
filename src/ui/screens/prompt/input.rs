//! A line of text with a cursor in it.

use unicode_segmentation::UnicodeSegmentation;

use crate::ui::text::{clean, width};

#[derive(Debug, Default)]
pub(super) struct Input {
    text: String,
    /// The byte that the cursor is on, always between two characters.
    cursor: usize,
}

impl Input {
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Replaces everything and puts the cursor at the end.
    pub fn set(&mut self, text: String) {
        self.cursor = text.len();
        self.text = text;
    }

    pub fn insert(&mut self, text: &str) {
        let line = clean(text.trim_matches(['\r', '\n']));
        self.text.insert_str(self.cursor, &line);
        self.cursor += line.len();
    }

    pub fn move_left(&mut self) {
        self.cursor = self.before_cursor();
    }

    pub fn move_right(&mut self) {
        let next = self.text[self.cursor..].graphemes(true).next();
        self.cursor += next.map_or(0, str::len);
    }

    pub fn delete_character(&mut self) {
        self.delete_from(self.before_cursor());
    }

    /// Deletes the word before the cursor and the spaces behind it.
    pub fn delete_word(&mut self) {
        let word = self.text[..self.cursor].trim_end();
        let space = word.char_indices().rfind(|(_, c)| c.is_whitespace());
        self.delete_from(space.map_or(0, |(index, c)| index + c.len_utf8()));
    }

    pub fn delete_to_start(&mut self) {
        self.delete_from(0);
    }

    fn delete_from(&mut self, start: usize) {
        self.text.replace_range(start..self.cursor, "");
        self.cursor = start;
    }

    /// Where the character before the cursor starts.
    fn before_cursor(&self) -> usize {
        let mut before = self.text[..self.cursor].grapheme_indices(true);
        before.next_back().map_or(0, |(index, _)| index)
    }

    /// What fits into `limit` columns before and after the cursor.
    pub fn visible(&self, limit: usize) -> (&str, &str) {
        let (before, after) = self.text.split_at(self.cursor);
        let before = end(before, limit);
        (before, start(after, limit - width(before)))
    }
}

/// The longest start of the text that fits.
fn start(text: &str, limit: usize) -> &str {
    let mut used = 0;
    let too_far = text.grapheme_indices(true).find(|(_, grapheme)| {
        used += width(grapheme);
        used > limit
    });
    too_far.map_or(text, |(index, _)| &text[..index])
}

/// The longest end of the text that fits.
fn end(text: &str, limit: usize) -> &str {
    let mut used = 0;
    let too_far = text.grapheme_indices(true).rev().find(|(_, grapheme)| {
        used += width(grapheme);
        used > limit
    });
    too_far.map_or(text, |(index, grapheme)| &text[index + grapheme.len()..])
}
