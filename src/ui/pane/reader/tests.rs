use jiff::Timestamp;

use super::*;
use crate::terminal::Screen;

const SIZE: Size = Size {
    columns: 40,
    rows: 6,
};

/// A program with this output, and a reader of it.
fn reading(output: &str) -> (Screen, Reader) {
    let mut screen = Screen::new(SIZE, 5_000);
    screen.feed(output.replace('\n', "\r\n").as_bytes());
    let reader = Reader::new(&screen.view(), SIZE);
    (screen, reader)
}

fn many(lines: usize) -> String {
    (1..=lines).map(|line| format!("line {line}\n")).collect()
}

/// Lets the engine answer as long as the reader asks. Returns what it told.
fn load(screen: &mut Screen, reader: &mut Reader, search: &str) -> Option<&'static str> {
    let mut told = None;
    while reader.wants_more() {
        let Some((before, count)) = reader.past().ask(Timestamp::UNIX_EPOCH) else {
            break;
        };
        told = reader.take(before, screen.history(before, count), search);
    }
    told
}

fn text_at_cursor(reader: &Reader) -> String {
    reader
        .line(reader.cursor().line)
        .expect("a line")
        .row
        .text()
}

fn run(reader: &mut Reader, cmds: &[Cmd]) {
    for cmd in cmds {
        reader.on_cmd(*cmd, "");
    }
}

#[test]
fn the_cursor_begins_at_the_one_of_the_program() {
    let (_, reader) = reading("one\ntwo");
    assert_eq!(reader.cursor(), Place { line: 1, column: 3 });
}

#[test]
fn older_lines_come_without_moving_the_view() {
    let (mut screen, mut reader) = reading(&many(300));
    let before: Vec<_> = reader.visible().map(|(_, line)| line.row.text()).collect();

    load(&mut screen, &mut reader, "");

    let after: Vec<_> = reader.visible().map(|(_, line)| line.row.text()).collect();
    assert_eq!(after, before);
    run(&mut reader, &[Cmd::MoveUp, Cmd::HalfUp, Cmd::HalfUp]);
    assert_eq!(text_at_cursor(&reader), "line 294");
    assert!(reader.below() > 0);
}

#[test]
fn the_top_is_the_oldest_line() {
    let (mut screen, mut reader) = reading(&many(900));

    run(&mut reader, &[Cmd::Top]);
    assert!(reader.is_searching());
    load(&mut screen, &mut reader, "");

    assert_eq!(text_at_cursor(&reader), "line 1");
    assert!(!reader.is_searching());
}

#[test]
fn a_search_goes_to_the_newest_match_and_on_to_older_ones() {
    let (mut screen, mut reader) = reading(&many(900));

    reader.look_for("line 45");
    assert_eq!(load(&mut screen, &mut reader, "line 45"), None);
    assert_eq!(text_at_cursor(&reader), "line 459");

    assert_eq!(reader.on_cmd(Cmd::PreviousMatch, "line 45"), Did::Moved);
    assert_eq!(text_at_cursor(&reader), "line 458");
    reader.on_cmd(Cmd::NextMatch, "line 45");
    assert_eq!(text_at_cursor(&reader), "line 459");
    assert_eq!(
        reader.on_cmd(Cmd::NextMatch, "line 45"),
        Did::Said(NO_NEWER)
    );
}

#[test]
fn a_search_without_a_match_ends_with_the_oldest_line() {
    let (mut screen, mut reader) = reading(&many(900));

    reader.look_for("nowhere");

    let told = load(&mut screen, &mut reader, "nowhere");
    assert_eq!(told, Some(NO_OLDER));
    assert!(!reader.is_searching());
    assert_eq!(text_at_cursor(&reader), "", "the cursor stays");
}

#[test]
fn a_selection_has_the_characters_between_its_ends() {
    let (_, mut reader) = reading("one two\na日b\nthree");
    reader.go_to(Place { line: 0, column: 4 });

    run(&mut reader, &[Cmd::Select, Cmd::MoveDown]);
    // The column 4 of the second line is behind its text.
    assert_eq!(reader.copied(), "two\na日b");
    run(&mut reader, &[Cmd::MoveLeft, Cmd::MoveLeft]);
    assert_eq!(reader.cursor().column, 1, "never inside of a character");
    assert_eq!(reader.copied(), "two\na日");
    assert_eq!(reader.selected_in(1), Some((0, 2)));

    run(&mut reader, &[Cmd::SelectLines]);
    assert_eq!(reader.copied(), "one two\na日b");
    run(&mut reader, &[Cmd::SelectLines]);
    assert!(!reader.has_selection());
    assert_eq!(reader.copied(), "a日b", "the line of the cursor");
}

/// Else a long command would break when it is pasted.
#[test]
fn a_line_that_was_wrapped_is_copied_as_one() {
    let long = "word ".repeat(12);
    let (_, mut reader) = reading(&format!("{long}end\nnext"));
    reader.go_to(Place::default());

    run(
        &mut reader,
        &[Cmd::SelectLines, Cmd::MoveDown, Cmd::MoveDown],
    );

    assert_eq!(reader.copied(), format!("{long}end\nnext"));
}

/// The last column stays free if a wide character doesn't fit into it.
#[test]
fn a_wrap_before_a_wide_character_adds_no_space() {
    let long = format!("{}日本", "x".repeat(39));
    let (_, mut reader) = reading(&long);
    reader.go_to(Place::default());

    run(&mut reader, &[Cmd::SelectLines, Cmd::MoveDown]);

    assert_eq!(reader.copied(), long);
}

#[test]
fn links_are_found_at_the_cursor() {
    let link = "see \x1b]8;;https://shop.example/a\x1b\\here\x1b]8;;\x1b\\ now";
    let (_, reader) = reading(link);

    let at = |column| reader.link_at(Place { line: 0, column });
    assert_eq!(at(3), None);
    assert_eq!(at(4), Some("https://shop.example/a"));
    assert_eq!(at(8), None);
    assert_eq!(reader.link_in(0), Some("https://shop.example/a"));
}
