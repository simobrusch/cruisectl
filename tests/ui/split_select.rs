//! What is marked on the screen is what gets copied.

use cruisectl::ui::app::Effect;
use fastrand::Rng;
use ratatui::buffer::Cell;
use ratatui::style::{Color, Modifier};

use super::split_support::*;
use super::support::*;

const SEED: u64 = 0x5eed_0c09_1ed7_e475;
const ROUNDS: u64 = 25;
/// How far the pointer goes in the pane.
const ROOM: (u16, u16) = (50, 30);

/// The part of the window that a pane has for its program.
struct Inside {
    left: u16,
    top: u16,
    size: (u16, u16),
}

fn inside(split: &mut Split, name: &str) -> Inside {
    split.write(name, "\x1b[2J\x1b[H@");
    let (left, top) = split.ui.place_of("@");
    split.write(name, "\x1b[2J\x1b[H");
    let size = split.size_of(name);
    Inside { left, top, size }
}

impl Inside {
    fn place(&self, (column, row): (u16, u16)) -> (u16, u16) {
        (self.left + column, self.top + row)
    }

    /// The rows, or only what is marked in them.
    fn rows(&self, split: &Split, only_marked: bool) -> Vec<String> {
        let buffer = split.ui.buffer();
        let row = |row| {
            let cells = (0..self.size.0).map(|column| &buffer[self.place((column, row))]);
            let is_marked = |cell: &&Cell| {
                !only_marked
                    || cell.modifier.contains(Modifier::REVERSED)
                    || cell.bg == Color::Yellow
            };
            let text: String = cells.filter(is_marked).map(Cell::symbol).collect();
            text.trim_end().to_string()
        };
        (0..self.size.1).map(row).collect()
    }
}

/// The text from one cell to the other, as the user reads it.
fn between(rows: &[String], from: (u16, u16), to: (u16, u16)) -> String {
    let (first, last) = if (from.1, from.0) <= (to.1, to.0) {
        (from, to)
    } else {
        (to, from)
    };
    let part = |row: u16| {
        let start = if row == first.1 { first.0 } else { 0 };
        let end = if row == last.1 { last.0 } else { u16::MAX };
        let cells = rows[usize::from(row)].chars().enumerate();
        let is_in = |index: usize| (usize::from(start)..=usize::from(end)).contains(&index);
        let text: String = cells.filter(|(i, _)| is_in(*i)).map(|(_, c)| c).collect();
        text.trim_end().to_string()
    };
    let parts: Vec<String> = (first.1..=last.1).map(part).collect();
    parts.join("\n").trim_matches('\n').to_string()
}

/// Nothing if only blank cells are marked.
fn copied(split: &mut Split) -> String {
    split.others.clear();
    split.keys("y");
    let copied = split.others.iter().find_map(|effect| match effect {
        Effect::Copy(text) => Some(text.trim_matches('\n').to_string()),
        _ => None,
    });
    copied.unwrap_or_default()
}

fn any_output(rng: &mut Rng, number: &mut usize) -> String {
    let lines = match rng.u8(0..10) {
        0 => return "\x1b[2J\x1b[H".into(),
        1 => return "\x1b[5A\rchanged\x1b[K\x1b[5B\r".into(),
        // More than the engine keeps.
        2 => 1_200,
        3 => 60,
        _ => rng.usize(1..6),
    };
    let line = |_| {
        *number += 1;
        format!("{} line {number}\n", "word ".repeat(rng.usize(0..6)))
    };
    (0..lines).map(line).collect()
}

fn any_place(rng: &mut Rng) -> (u16, u16) {
    (rng.u16(0..ROOM.0), rng.u16(0..ROOM.1))
}

#[test]
fn what_is_marked_is_copied_whatever_arrives_during_the_drag() {
    let mut with_text = 0;
    for round in 0..ROUNDS {
        let rng = &mut Rng::with_seed(SEED ^ round);
        let mut split = Split::columns(LARGE, &["alpha", "bravo"]);
        let pane = inside(&mut split, "bravo");
        let number = &mut 0;
        for _ in 0..rng.usize(1..30) {
            split.write("bravo", &any_output(rng, number));
        }
        if rng.bool() {
            let (columns, rows) = split.size_of("bravo");
            split.resize_elsewhere("bravo", (columns, rows + 9));
        }
        split.answers_late = rng.bool();
        split.tick();

        let from = any_place(rng);
        let before = pane.rows(&split, false);
        split.mouse(LEFT, pane.place(from));
        let mut to = from;
        for step in 0..rng.usize(2..8) {
            for _ in 0..rng.usize(0..3) {
                split.write("bravo", &any_output(rng, number));
            }
            if rng.bool() {
                split.answer_late();
            }
            to = any_place(rng);
            split.mouse(DRAG, pane.place(to));
            let after = pane.rows(&split, false);
            assert_eq!(after, before, "round {round}, step {step}");
        }
        split.mouse(UP, pane.place(to));
        split.write("bravo", &any_output(rng, number));
        split.answer_late();
        split.tick();

        let marked = pane.rows(&split, true).join("\n");
        let marked = marked.trim_matches('\n');
        assert_eq!(marked, between(&before, from, to), "round {round}");
        assert_eq!(copied(&mut split), marked, "round {round}");
        with_text += u64::from(!marked.is_empty());
    }
    assert!(with_text > ROUNDS / 2, "{with_text} rounds with text");
}

#[test]
fn a_drag_stays_in_its_pane_if_two_show_the_same_session() {
    let mut split = Split::columns(LARGE, &["alpha", "alpha"]);
    split.write("alpha", "\x1b[2J\x1b[Hone two\nthree four\n");
    let places = split.ui.places_of("three four");
    let [_, (left, top)] = places[..] else {
        panic!("not in two panes\n{}", split.ui.text());
    };
    split.drag((left, top), (left + 4, top));
    assert_eq!(copied(&mut split), "three");
}
