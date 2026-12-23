//! How much a program can make us keep, send and do.

use super::*;

/// A message to the UI may have 16 MiB.
const MAX_JSON: usize = 4 * 1024 * 1024;
const WIDE: Size = Size {
    columns: 400,
    rows: 100,
};

fn json(value: &impl serde::Serialize) -> usize {
    serde_json::to_string(value).expect("json").len()
}

/// A character of four bytes with six accents of four bytes.
fn largest_cell() -> String {
    format!("\u{1d400}{}", "\u{1d167}".repeat(6))
}

/// Every cell with colors and an underline of its own.
fn styled(cells: usize, text: &str) -> String {
    let cell = |index: usize| {
        let (a, b) = (index / 256 % 256, index % 256);
        format!("\x1b[1;2;3;7;8;9;4:3;38;2;255;{a};{b};48;2;254;{b};{a};58;2;253;{a};{b}m{text}")
    };
    (0..cells).map(cell).collect()
}

fn assert_small(output: &str) {
    let mut screen = Screen::new(WIDE, 5_000);
    let blank = screen.view();
    screen.feed(output.as_bytes());

    let view = screen.view();
    assert!(json(&view) < MAX_JSON, "view: {}", json(&view));
    let changes = json(&view.changes_since(&blank));
    assert!(changes < MAX_JSON, "changes: {changes}");
    let page = json(&screen.history(0, 5_000));
    assert!(page < MAX_JSON, "page: {page}");
}

#[test]
fn one_long_link_in_many_colors_stays_small() {
    let link = format!("\x1b]8;;https://example.com/{}\x07", "x".repeat(2_000));

    assert_small(&(link + &styled(100_000, "x")));
}

#[test]
fn the_largest_cells_stay_small() {
    assert_small(&styled(60_000, &largest_cell()));
}

#[test]
fn many_long_links_stay_small() {
    let link = |index| format!("\x1b]8;;https://example.com/{index:0>1900}\x07xy");

    assert_small(&(0..2_000).map(link).collect::<String>());
}

#[test]
fn signs_that_json_escapes_stay_small() {
    assert_small(&r#""\"#.repeat(1_500_000));
}

#[test]
fn a_tiny_window_for_a_moment_keeps_the_history() {
    let mut screen = Screen::new(size(80, 24), 5_000);
    screen.feed("a short line\r\n".repeat(5_000).as_bytes());
    let before = screen.history_len();

    screen.resize(size(1, 1));
    screen.resize(size(80, 24));

    assert_eq!(screen.history_len(), before);
}

#[test]
fn a_repeat_ends_with_the_line() {
    let row = |output: &str| {
        let rows = after(output).view().rows;
        assert_eq!(rows[1], Row::default(), "{output:?}");
        rows[0].text()
    };

    assert_eq!(row("x\x1b[65535b"), "x".repeat(40));
    assert_eq!(row("x\x1b[3b"), "xxxx");
    assert_eq!(row("世\x1b[65535b"), "世".repeat(20));
    assert_eq!(row("a世\x1b[65535b"), format!("a{}", "世".repeat(19)));
    // The line is already full.
    let full = "x".repeat(40);
    assert_eq!(row(&format!("{full}\x1b[5b")), full);
}

#[test]
fn a_repeat_with_insert_mode_moves_the_rest_of_the_line() {
    let row = |output: &str| after(output).view().rows[0].text();

    assert_eq!(row("abc\r\x1b[4hx\x1b[3b"), "xxxxabc");
    assert_eq!(row("abc\r\x1b[4h世\x1b[2b-"), "世世世-abc");
    assert_eq!(row("abc\r\x1b[4hx\x1b[65535b"), "x".repeat(40));
    // The mode stays on.
    assert_eq!(row("abc\r\x1b[4hx\x1b[b\ry"), "yxxabc");
}

#[test]
fn a_short_sequence_never_costs_more_than_a_line() {
    let heaviest = |output: &str| {
        let mut screen = Screen::new(size(200, 60), 100);
        screen.feed(output.as_bytes());
        screen.parts.expect("parts").emulator.heaviest
    };

    for start in ["", "\x1b[4h", "\x1b[4h\x1b[!p"] {
        for character in ["x", "世"] {
            let cells = heaviest(&format!("{start}{character}\x1b[65535b"));
            assert!((1..=200).contains(&cells), "{start:?} {cells}");
        }
    }
    assert_eq!(heaviest("\x1b#8"), 0);
    assert_eq!(after("\x1b#8").view().rows, vec![Row::default(); 4]);
}

#[test]
fn a_very_large_window_stays_empty_beyond_the_program() {
    let mut screen = Screen::new(size(1_000, 300), 0);
    assert_eq!(screen.program_size(), size(500, 200));

    screen.feed(format!("{}\x1b[999;999Hx", "a".repeat(501)).as_bytes());

    let view = screen.view();
    assert_eq!((view.size, view.rows.len()), (size(1_000, 300), 300));
    assert_eq!((view.rows[0].width(), view.rows[1].width()), (500, 1));
    assert_eq!((view.cursor.row, view.cursor.column), (199, 499));
    assert_eq!(view.rows[200..], vec![Row::default(); 100]);
}

#[test]
fn a_page_ends_at_its_limit_and_the_next_goes_on() {
    let mut screen = Screen::new(size(500, 4), 5_000);
    let line = |index| format!("{index:>04}{}\r\n", "\\".repeat(496));
    screen.feed((0..5_500).map(line).collect::<String>().as_bytes());

    let first = screen.history(0, 5_000);
    assert!(
        first.more && first.rows.len() < 5_000,
        "{}",
        first.rows.len()
    );
    let all = first.rows.len();
    let next = screen.history(all, 5_000).rows;
    let number = |row: &Row| row.text()[..4].parse::<usize>().expect("a number");
    let (last, start) = (next.last().map(number), first.rows.first().map(number));
    assert_eq!(last.map(|number| number + 1), start);
}

#[test]
fn very_wide_lines_are_kept_only_up_to_a_limit() {
    let mut screen = Screen::new(size(500, 10), 50_000);
    screen.feed("x\r\n".repeat(50_000).as_bytes());

    let cells = screen.history_len() * 500;
    assert!(cells * 24 <= 64 * 1024 * 1024, "{cells} cells");
}

#[test]
fn a_smaller_budget_takes_the_oldest_lines() {
    let budget = 100 * 1024;
    let lines: String = (1..=1_000).map(|n| format!("{n}\r\n")).collect();
    let mut screen = Screen::new(size(100, 4), 10_000);
    screen.feed(lines.as_bytes());
    let mut hidden = Screen::new(size(100, 4), 10_000);
    hidden.feed(lines.as_bytes());
    hidden.feed(b"\x1b[?1049h");

    screen.set_history_budget(budget);
    hidden.set_history_budget(budget);
    hidden.feed(b"\x1b[?1049l");

    for screen in [&mut screen, &mut hidden] {
        let kept = screen.history_len();
        assert!((20..=budget / 2_400).contains(&kept), "{kept}");
        assert_eq!(screen.history(0, 1).rows[0].text(), "997");
        screen.feed(lines.as_bytes());
        assert!(screen.history_len() <= budget / 2_400);
    }

    // With more room again, more lines stay.
    screen.set_history_budget(100 * budget);
    screen.feed(lines.as_bytes());
    assert!(screen.history_len() > 900, "{}", screen.history_len());
}

#[test]
fn the_largest_window_loses_colors_but_no_text() {
    let largest = size(500, 200);
    let mut screen = Screen::new(largest, 0);
    screen.feed(styled(cells(largest), "x").as_bytes());

    let view = screen.view();

    assert_eq!(texts(&view.rows).concat(), "x".repeat(cells(largest)));
    let runs: usize = view.rows.iter().map(|row| row.runs.len()).sum();
    assert!((40_000..=40_300).contains(&runs), "{runs} runs");
    assert!(json(&view) < MAX_JSON);
}

#[test]
fn the_history_is_counted_while_the_program_writes() {
    let mut screen = Screen::new(size(100, 4), 10_000);
    screen.parts.as_mut().expect("parts").emulator =
        Emulator::with_budget(size(100, 4), 10_000, 1024 * 1024);
    let line = "\x1b[58;5;1mx\x1b[58;5;2mx".repeat(50) + "\r\n";

    screen.feed(line.repeat(1_000).as_bytes());

    assert!(screen.history_len() < 200, "{}", screen.history_len());
}

#[test]
fn a_complete_update_does_not_read_the_screen() {
    let mut screen = after("");
    // Any reading would now be a crash.
    screen.parts.as_mut().expect("parts").emulator.break_down();

    assert_eq!(screen.feed(b"\x1b[?2026hnew\x1b[?2026l"), []);
    assert_eq!(screen.feed(b"\x1b[?2026hnew"), [Effect::Broken]);
}
