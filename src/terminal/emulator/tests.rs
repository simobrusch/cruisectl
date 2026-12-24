use super::budget::CELL;
use super::*;
use crate::terminal::Effect;

const SIZE: Size = Size {
    columns: 100,
    rows: 4,
};
const BUDGET: usize = 1024 * 1024;

fn feed(emulator: &mut Emulator, output: &str) {
    for piece in output.as_bytes().chunks(4 * 1024) {
        emulator.mark();
        emulator.feed(piece, &Colors::default(), &mut Effects::default());
        emulator.count();
        emulator.trim_history();
    }
}

fn taken(emulator: &Emulator) -> usize {
    let grid = emulator.term.grid();
    let lines = grid.topmost_line().0..=grid.bottommost_line().0;
    lines.map(|line| bytes(&grid[Line(line)][..])).sum()
}

#[test]
fn an_answer_with_text_is_refused() {
    let mut emulator = Emulator::new(SIZE, 0);
    let mut answers = |answer: &str| {
        let mut effects = Effects::default();
        let event = Event::PtyWrite(answer.to_owned());
        emulator.handle(event, &Colors::default(), &mut effects);
        effects.into_list()
    };

    assert_eq!(answers("\x1b[0n"), [Effect::Answer(b"\x1b[0n".to_vec())]);
    for text in ["reboot\r", "\x1b]lreboot\x1b\\", "\x1b[0n\r"] {
        assert_eq!(answers(text), [], "{text:?}");
    }
}

#[test]
fn the_history_stays_within_its_bytes_and_loses_the_oldest_lines() {
    let mut emulator = Emulator::with_budget(SIZE, 100_000, BUDGET);
    for line in 0..2_000 {
        let cells = "\x1b[58;5;1mx\x1b[58;5;2mx".repeat(48);
        feed(&mut emulator, &format!("{line:>04}{cells}\r\n"));
    }

    assert!(taken(&emulator) < 2 * BUDGET, "{} bytes", taken(&emulator));
    let newest = emulator.history(emulator.first(), 1).rows[0].text();
    assert!(newest.starts_with("1996x"), "{newest}");
    let kept = emulator.history_len();
    assert!((50..200).contains(&kept), "{kept} lines");
    // Short lines have their room again.
    feed(&mut emulator, &"\r\n".repeat(2_000));
    assert_eq!(emulator.history_len(), BUDGET / (100 * CELL));
}

#[test]
fn a_link_over_many_cells_counts_once() {
    let mut emulator = Emulator::with_budget(SIZE, 300, BUDGET);
    emulator.link(Some("https://example.com/"));
    feed(&mut emulator, &"x".repeat(100 * 304));

    assert_eq!(emulator.history_len(), 300);
}

#[test]
fn a_wider_window_keeps_fewer_lines() {
    let mut emulator = Emulator::with_budget(SIZE, 100_000, BUDGET);
    feed(&mut emulator, &"x\r\n".repeat(2_000));
    for alternate in ["", "\x1b[?1049h"] {
        feed(&mut emulator, alternate);
        emulator.resize(Size {
            columns: 1_000,
            rows: 4,
        });
        feed(&mut emulator, "\x1b[?1049l");
        assert!(taken(&emulator) < 2 * BUDGET);
        assert!(emulator.history_len() > 30);
    }
    emulator.resize(SIZE);
    feed(&mut emulator, &"x\r\n".repeat(2_000));
    assert_eq!(emulator.history_len(), BUDGET / (100 * CELL));
}

#[test]
fn a_link_of_its_own_for_each_cell_counts_more() {
    let mut emulator = Emulator::with_budget(SIZE, 100_000, BUDGET);
    for index in 0..100 * 200 {
        emulator.link(Some(&format!("https://example.com/{}", index % 10)));
        feed(&mut emulator, "x");
    }

    // Without the size of the links more than 60 lines would fit.
    let kept = emulator.history_len();
    assert!((20..40).contains(&kept), "{kept} lines");
}
