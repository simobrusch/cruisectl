//! The numbers of the lines: a line keeps its own as long as it is there.

use std::collections::BTreeMap;

use fastrand::Rng;

use super::*;

fn numbered(lines: std::ops::Range<usize>) -> String {
    lines.map(|line| format!("line {line}\r\n")).collect()
}

/// All lines above the screen, by their numbers.
fn history(screen: &mut Screen) -> BTreeMap<u64, String> {
    let page = above(screen, usize::MAX);
    (page.first..).zip(texts(&page.rows)).collect()
}

#[test]
fn a_line_keeps_its_number_while_it_moves_up() {
    let mut screen = screen(40, 4);
    for step in 0..60 {
        screen.feed(numbered(step * 7..(step + 1) * 7).as_bytes());

        let view = screen.view();
        for (number, text) in (view.first..).zip(texts(&view.rows)).take(3) {
            assert_eq!(text, format!("line {number}"));
        }
        for (number, text) in history(&mut screen) {
            assert_eq!(text, format!("line {number}"));
        }
    }
    assert_eq!(screen.history_len(), 100, "it is full");
}

#[test]
fn a_line_without_a_place_gets_a_new_number_for_the_rest() {
    // Each of these moves more than there is room for, or clears the history.
    let moves = ["\r\n".repeat(300), "\x1b[3J".into(), "\x1bc".into()];
    for all in moves {
        let mut screen = after(numbered(0..50));
        let before = screen.view().first;
        screen.feed(format!("{all}{}", numbered(0..9)).as_bytes());

        let view = screen.view();
        assert!(view.first > before + 4, "{} {before}", view.first);
        let page = screen.history(before, 9);
        assert_eq!((page.rows.len(), page.more), (0, false));
    }
}

#[test]
fn another_width_begins_anew() {
    let mut screen = after(numbered(0..50));
    let old = screen.view();
    screen.resize(size(50, 4));

    let oldest = *history(&mut screen).keys().next().expect("a line");
    assert!(oldest >= old.first + 4, "{oldest}");
    assert_eq!(screen.history(old.first, 9).rows, []);
    // It counts on from there.
    let first = screen.view().first;
    screen.feed(b"\r\n\r\n");
    assert_eq!(screen.view().first, first + 2);
}

#[test]
fn another_height_keeps_the_numbers() {
    let mut screen = Screen::new(size(40, 10), 100);
    screen.feed(numbered(0..90).as_bytes());
    let old = screen.view();
    let lines = |view: &View| -> Vec<_> { (view.first..).zip(texts(&view.rows)).collect() };

    for rows in [4, 30, 10] {
        screen.resize(size(40, rows));
        let view = screen.view();
        for line in lines(&view).iter().filter(|(_, text)| !text.is_empty()) {
            assert_eq!(line.1, format!("line {}", line.0));
        }
        // What the old view had above it is there without a gap.
        let page = screen.history(old.first, 5);
        assert_eq!(page.first, old.first - 5);
        assert_eq!(texts(&page.rows)[4], format!("line {}", old.first - 1));
    }
    assert_eq!(lines(&screen.view()), lines(&old));
}

#[test]
fn the_alternate_screen_changes_no_number() {
    let mut screen = after(numbered(0..50));
    let before = history(&mut screen);
    screen.feed(b"\x1b[?1049h");
    screen.feed("text\r\n".repeat(500).as_bytes());
    assert_eq!(above(&mut screen, 9).rows, []);
    screen.feed(b"\x1b[?1049l");
    assert_eq!(history(&mut screen), before);
}

/// The mark in the first column must never show, wherever it ends up.
#[test]
fn counting_leaves_no_trace() {
    let mut screen = after(numbered(0..50));
    screen.feed(b"\x1b[?1049h");
    screen.resize(size(40, 9));
    screen.resize(size(41, 9));
    screen.feed(b"\x1b[?1049l");
    screen.feed(numbered(50..90).as_bytes());

    let numbers: Vec<_> = history(&mut screen).into_iter().collect();
    for (number, text) in numbers.windows(2).map(|two| (two[1].0, &two[1].1)) {
        assert_eq!(number, numbers[0].0 + number - numbers[0].0, "{text}");
    }
    assert!(above(&mut screen, 200).rows.iter().all(|row| !row.wraps));
}

/// A number that two different lines have would put text into the wrong place.
#[test]
fn whatever_a_program_does_no_number_is_used_twice() {
    let moves = [
        "\r\n",
        "\x1b[2J",
        "\x1b[3J",
        "\x1b[7S",
        "\x1b[1;2r\x1b[9;9H\n\n\x1b[r",
        "\x1b[4;9H\n\n\n",
        "\x1b[?1049h",
        "\x1b[?1049l",
        "\x1b[2T",
        "\x1bM",
        "\x1b[?2026h",
        "\x1b[?2026l",
    ];
    for seed in 0..300 {
        let mut random = Rng::with_seed(seed);
        let mut screen = Screen::new(size(40, 4), [1, 30][random.usize(..2)]);
        let mut known = BTreeMap::new();
        for step in 0..60 {
            let output: String = (0..random.usize(..12))
                .map(|index| {
                    format!(
                        "{}{seed}-{step}-{index}",
                        random.choice(moves).expect("one")
                    )
                })
                .collect();
            screen.feed(output.as_bytes());
            for (number, text) in history(&mut screen) {
                let before = known.entry(number).or_insert_with(|| text.clone());
                assert_eq!(*before, text, "{number} in {seed}");
            }
        }
    }
}
