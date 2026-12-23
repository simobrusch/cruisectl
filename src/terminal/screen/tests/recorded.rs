//! What real programs write, and the screen that belongs to it.
//!
//! The recordings were made with a small script: it started each program in a
//! new terminal of 60x12 cells with `TERM=xterm-256color`, in a folder with
//! made-up files, typed a few keys and kept all bytes up to there. Nobody
//! answered the questions of the programs. The screens were checked by eye and
//! against a second emulator, `vt100`, which the tests still do.

use std::num::NonZero;

use super::*;

const COLUMNS: NonZero<u16> = NonZero::new(60).expect("not zero");
const ROWS: NonZero<u16> = NonZero::new(12).expect("not zero");

struct Recording {
    output: &'static [u8],
    /// The text of all rows, without blanks at their ends.
    screen: &'static str,
    /// The row and the column.
    cursor: (u16, u16),
}

macro_rules! recording {
    ($name:literal, $cursor:expr) => {
        Recording {
            output: include_bytes!(concat!("recordings/", $name, ".bin")),
            screen: include_str!(concat!("recordings/", $name, ".txt")),
            cursor: $cursor,
        }
    };
}

fn assert_shows(recording: &Recording) {
    let mut screen = screen(COLUMNS.get(), ROWS.get());
    screen.feed(recording.output);
    let view = screen.view();
    let shown: Vec<_> = texts(&view.rows);
    let shown: Vec<_> = shown.iter().map(|row| row.trim_end()).collect();

    let expected = recording.screen.trim_end();
    let text = shown.join("\n");
    assert_eq!(text.trim_end(), expected, "\n{text}");
    assert_eq!((view.cursor.row, view.cursor.column), recording.cursor);

    let mut other = vt100::Parser::new(ROWS, COLUMNS, 0);
    other.process(recording.output);
    let rows: Vec<_> = other.screen().rows(0, COLUMNS.get()).collect();
    let rows = rows.iter().map(|row| row.trim_end());
    assert!(rows.eq(shown), "the other emulator shows something else");
}

#[test]
fn a_shell_with_colors_and_an_edited_line() {
    assert_shows(&recording!("bash", (6, 20)));
}

#[test]
fn a_pager_with_a_search() {
    assert_shows(&recording!("less", (11, 1)));
}

#[test]
fn a_history_drawn_with_lines() {
    assert_shows(&recording!("git-log", (11, 1)));
}

#[test]
fn a_list_to_choose_from() {
    assert_shows(&recording!("fzf", (1, 5)));
}

#[test]
fn an_interpreter_with_an_error() {
    assert_shows(&recording!("python", (11, 4)));
}

#[test]
fn vim_with_two_windows() {
    assert_shows(&recording!("vim", (0, 4)));
}

#[test]
fn neovim_with_two_windows() {
    assert_shows(&recording!("neovim", (4, 9)));
}
