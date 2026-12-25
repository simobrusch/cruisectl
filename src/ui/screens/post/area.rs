//! A text of several lines with a cursor in it. Long lines go on in the next row.

use std::cell::Cell;
use std::ops::Range;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use unicode_segmentation::UnicodeSegmentation;

use crate::ui::screens::prompt::input::typed_character;
use crate::ui::text::{clean, width};

#[derive(Debug)]
pub(in crate::ui) struct Area {
    text: String,
    /// The byte that the cursor is on, always between two characters.
    cursor: usize,
    /// The columns when it was drawn last, for the keys that go up and down.
    columns: Cell<usize>,
    /// The first visible row.
    top: Cell<usize>,
}

/// Where the cursor is in the rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::ui) struct Place {
    pub row: usize,
    pub column: usize,
}

impl Area {
    /// With the cursor at the end.
    pub fn new(text: String) -> Self {
        Self {
            cursor: text.len(),
            text,
            columns: Cell::new(80),
            top: Cell::new(0),
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn before_cursor(&self) -> &str {
        &self.text[..self.cursor]
    }

    /// `false` if the key has no use here.
    pub fn on_key(&mut self, event: KeyEvent) -> bool {
        let is_ctrl = event.modifiers == KeyModifiers::CONTROL;
        match event.code {
            KeyCode::Enter => self.insert("\n"),
            KeyCode::Backspace => self.delete(self.previous()),
            KeyCode::Delete => {
                let end = self.next();
                self.text.replace_range(self.cursor..end, "");
            }
            KeyCode::Left => self.cursor = self.previous(),
            KeyCode::Right => self.cursor = self.next(),
            KeyCode::Up => self.move_rows(-1),
            KeyCode::Down => self.move_rows(1),
            KeyCode::Home => self.cursor = self.row().start,
            KeyCode::End => self.cursor = self.end_of(&self.row()),
            KeyCode::Char('w') if is_ctrl => self.delete(self.start_of_word()),
            KeyCode::Char('u') if is_ctrl => {
                let line = self.before_cursor().rfind('\n').map_or(0, |at| at + 1);
                self.delete(line);
            }
            KeyCode::Char(c) => match typed_character(c, event.modifiers) {
                Some(c) => self.insert(&c.to_string()),
                None => return false,
            },
            _ => return false,
        }
        true
    }

    pub fn insert(&mut self, text: &str) {
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        self.text.insert_str(self.cursor, &text);
        self.cursor += text.len();
    }

    /// Puts something else in the place of what stands between here and the
    /// cursor.
    pub fn replace_from(&mut self, start: usize, text: &str) {
        self.delete(start);
        self.insert(text);
    }

    fn delete(&mut self, start: usize) {
        self.text.replace_range(start..self.cursor, "");
        self.cursor = start;
    }

    fn previous(&self) -> usize {
        let mut before = self.before_cursor().grapheme_indices(true);
        before.next_back().map_or(0, |(at, _)| at)
    }

    fn next(&self) -> usize {
        let next = self.text[self.cursor..].graphemes(true).next();
        self.cursor + next.map_or(0, str::len)
    }

    fn start_of_word(&self) -> usize {
        let word = self.before_cursor().trim_end();
        let space = word.char_indices().rfind(|(_, c)| c.is_whitespace());
        space.map_or(0, |(at, c)| at + c.len_utf8())
    }

    /// The bytes of each row.
    pub fn rows(&self) -> Vec<Range<usize>> {
        let columns = self.columns.get();
        let mut rows = Vec::new();
        let mut start = 0;
        for line in self.text.split('\n') {
            rows.extend(broken(line, columns).map(|row| start + row.start..start + row.end));
            start += line.len() + 1;
        }
        rows
    }

    /// What a row shows.
    pub fn shown(&self, row: &Range<usize>) -> String {
        self.text[row.clone()].graphemes(true).map(clean).collect()
    }

    fn row(&self) -> Range<usize> {
        let rows = self.rows();
        rows[self.row_in(&rows)].clone()
    }

    /// The last row that starts before the cursor or at it.
    fn row_in(&self, rows: &[Range<usize>]) -> usize {
        let after = rows.partition_point(|row| row.start <= self.cursor);
        after.saturating_sub(1)
    }

    pub fn place(&self) -> Place {
        let rows = self.rows();
        let row = self.row_in(&rows);
        let before = &self.text[rows[row].start..self.cursor];
        Place {
            row,
            column: columns_of(before),
        }
    }

    fn move_rows(&mut self, by: isize) {
        let now = self.place();
        if let Some(row) = now.row.checked_add_signed(by) {
            self.point(row, now.column);
        }
    }

    /// Puts the cursor on the character in a column of a row, or behind the last
    /// one.
    pub fn point(&mut self, row: usize, column: usize) {
        let rows = self.rows();
        let Some(range) = rows.get(row) else {
            return;
        };
        let end = self.end_of(range);
        let mut used = 0;
        let mut letters = self.text[range.start..end].grapheme_indices(true);
        let here = letters.find(|(_, letter)| {
            used += columns_of(letter);
            used > column
        });
        self.cursor = here.map_or(end, |(at, _)| range.start + at);
    }

    /// The last place in a row. The one behind the end of a broken row is the
    /// start of the next one.
    fn end_of(&self, row: &Range<usize>) -> usize {
        let is_broken = row.end < self.text.len() && !self.text[row.end..].starts_with('\n');
        let mut letters = self.text[row.clone()].grapheme_indices(true);
        match letters.next_back() {
            Some((at, _)) if is_broken => row.start + at,
            _ => row.end,
        }
    }

    /// The rows that are visible with so much room, so that the cursor is among
    /// them.
    pub fn view(&self, columns: usize, height: usize) -> Range<usize> {
        self.columns.set(columns.max(1));
        let (rows, row) = (self.rows().len(), self.place().row);
        let lowest = (row + 1).saturating_sub(height);
        let top = self.top.get().clamp(lowest, row.max(lowest));
        let top = top.min(rows.saturating_sub(height).max(lowest));
        self.top.set(top);
        top..rows.min(top + height)
    }
}

/// A character that would do something to the terminal shows as a space or not
/// at all, so its own width doesn't count.
fn columns_of(text: &str) -> usize {
    text.graphemes(true)
        .map(|letter| width(&clean(letter)))
        .sum()
}

/// A line in rows, broken behind a space if there is one.
fn broken(line: &str, columns: usize) -> impl Iterator<Item = Range<usize>> {
    let mut rows = Vec::new();
    let (mut start, mut used, mut space) = (0, 0, None);
    for (at, letter) in line.grapheme_indices(true) {
        let columns_here = columns_of(letter);
        if used + columns_here > columns && at > start {
            let end = space.take().unwrap_or(at);
            rows.push(start..end);
            start = end;
            used = columns_of(&line[start..at]);
        }
        used += columns_here;
        if letter == " " {
            space = Some(at + letter.len());
        }
    }
    rows.push(start..line.len());
    rows.into_iter()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(text: &str, columns: usize) -> Area {
        let area = Area::new(text.into());
        area.view(columns, 10);
        area
    }

    fn press(area: &mut Area, codes: &[KeyCode]) {
        for code in codes {
            assert!(area.on_key((*code).into()), "{code:?}");
        }
    }

    fn shown(area: &Area) -> Vec<String> {
        area.rows().iter().map(|row| area.shown(row)).collect()
    }

    #[test]
    fn long_lines_go_on_in_the_next_row() {
        let long = area("One two three\n\nabcdefghijkl", 8);
        assert_eq!(shown(&long), ["One two ", "three", "", "abcdefgh", "ijkl"]);
        assert_eq!(long.place(), Place { row: 4, column: 4 });
        assert_eq!(shown(&area("", 8)), [""]);
        assert_eq!(shown(&area("One\n", 8)), ["One", ""]);
        // Wider than the window.
        assert_eq!(shown(&area("漢字", 1)), ["漢", "字"]);
    }

    #[test]
    fn the_cursor_goes_through_rows_and_lines() {
        use KeyCode::{Down, End, Home, Left, Right, Up};
        let mut text = area("One two three\nab", 8);
        press(&mut text, &[Up]);
        assert_eq!(text.place(), Place { row: 1, column: 2 });
        press(&mut text, &[Up, End]);
        assert_eq!(text.place(), Place { row: 0, column: 7 });
        press(&mut text, &[Right]);
        assert_eq!(text.place(), Place { row: 1, column: 0 });
        press(&mut text, &[Left, Home, Up]);
        assert_eq!(text.place(), Place { row: 0, column: 0 });
        press(&mut text, &[Down, Down, Down, End]);
        assert_eq!(text.before_cursor(), text.text());
    }

    #[test]
    fn typing_and_deleting_keep_characters_whole() {
        use KeyCode::{Backspace, Char, Delete, Enter, Left};
        let mut text = area("Zoë 👩‍👩‍👧", 20);
        press(&mut text, &[Backspace, Backspace, Backspace, Char('é')]);
        press(&mut text, &[Enter, Char('x'), Left, Delete]);
        assert_eq!(text.text(), "Zoé\n");
        text.insert("one two\r\nthree four");
        text.on_key(KeyEvent::new(Char('w'), KeyModifiers::CONTROL));
        assert_eq!(text.text(), "Zoé\none two\nthree ");
        text.on_key(KeyEvent::new(Char('u'), KeyModifiers::CONTROL));
        assert_eq!(text.text(), "Zoé\none two\n");
        assert!(!text.on_key(KeyEvent::new(Char('k'), KeyModifiers::CONTROL)));
        assert!(!text.on_key(KeyCode::F(1).into()));
    }

    #[test]
    fn a_click_puts_the_cursor_there() {
        let mut text = area("a漢b\nlast", 20);
        text.point(0, 2);
        assert_eq!(text.before_cursor(), "a");
        text.point(0, 90);
        assert_eq!(text.before_cursor(), "a漢b");
        text.point(9, 0);
        assert_eq!(text.before_cursor(), "a漢b");
    }

    #[test]
    fn the_cursor_stays_in_view() {
        let mut text = area("1\n2\n3\n4\n5", 20);
        assert_eq!(text.view(20, 2), 3..5);
        text.point(0, 0);
        assert_eq!(text.view(20, 2), 0..2);
        text.point(1, 0);
        assert_eq!(text.view(20, 2), 0..2);
        assert_eq!(text.view(20, 9), 0..5);
    }

    #[test]
    fn nothing_in_the_text_controls_the_terminal() {
        let text = area("a\tb\u{1b}[2J", 20);
        assert_eq!(text.text(), "a\tb\u{1b}[2J", "it is sent as it is");
        assert!(!shown(&text)[0].contains(['\t', '\u{1b}']));
    }
}
