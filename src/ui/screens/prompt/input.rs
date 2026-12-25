//! A line of text with a cursor in it.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use unicode_segmentation::UnicodeSegmentation;

use crate::ui::text::{clean, width};

#[derive(Debug, Default)]
pub(in crate::ui) struct Input {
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

    /// Every character is text here, whatever it is bound to elsewhere.
    pub fn on_key(&mut self, event: KeyEvent) {
        let is_ctrl = event.modifiers == KeyModifiers::CONTROL;
        match event.code {
            KeyCode::Backspace => self.delete_character(),
            KeyCode::Left => self.move_left(),
            KeyCode::Right => self.move_right(),
            KeyCode::Char('w') if is_ctrl => self.delete_word(),
            KeyCode::Char('u') if is_ctrl => self.delete_to_start(),
            KeyCode::Char(c) => {
                if let Some(c) = typed_character(c, event.modifiers) {
                    self.insert(&c.to_string());
                }
            }
            _ => {}
        }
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

    /// Puts the cursor on the character in a column, where `limit` columns are
    /// visible, or behind the last one. Nothing happens if the text isn't the
    /// one that was clicked.
    pub fn point(&mut self, text: &str, limit: usize, column: usize) {
        if self.text != text {
            return;
        }
        let (before, after) = self.visible(limit);
        let first = self.cursor - before.len();
        let shown = &self.text[first..self.cursor + after.len()];
        self.cursor = first + start(shown, column).len();
    }

    /// What fits into `limit` columns before and after the cursor.
    pub fn visible(&self, limit: usize) -> (&str, &str) {
        let (before, after) = self.text.split_at(self.cursor);
        let before = end(before, limit);
        (before, start(after, limit - width(before)))
    }
}

/// The character that was typed, or `None` for a shortcut such as `Ctrl+d`.
pub(in crate::ui) fn typed_character(c: char, modifiers: KeyModifiers) -> Option<char> {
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
