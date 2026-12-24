mod attacks;
mod limits;
mod lines;
mod queries;
mod random;
mod recorded;

use super::*;
use crate::terminal::{
    Button, Color, CursorShape, Held, Marks, MouseAction, MouseEvents, MouseFormat, Rgb, Row, Run,
    Underline,
};

fn size(columns: u16, rows: u16) -> Size {
    Size { columns, rows }
}

fn cells(size: Size) -> usize {
    usize::from(size.columns) * usize::from(size.rows)
}

fn screen(columns: u16, rows: u16) -> Screen {
    Screen::new(size(columns, rows), 100)
}

/// A screen of 40x4 that got this.
fn after(output: impl AsRef<[u8]>) -> Screen {
    let mut screen = screen(40, 4);
    screen.feed(output.as_ref());
    screen
}

fn texts(rows: &[Row]) -> Vec<String> {
    rows.iter().map(Row::text).collect()
}

/// The newest lines above the screen.
fn above(screen: &mut Screen, count: usize) -> Page {
    let first = screen.view().first;
    screen.history(first, count)
}

fn first_run(output: &str) -> Run {
    let view = after(output).view();
    view.rows[0].runs.first().expect("some text").clone()
}

#[test]
fn text_lands_where_the_program_puts_it() {
    let view = after("one\r\ntwo\x1b[4;38Hend").view();

    assert_eq!(
        texts(&view.rows),
        ["one", "two", "", &format!("{}end", " ".repeat(37))]
    );
    assert_eq!(view.size, size(40, 4));
    assert_eq!((view.cursor.row, view.cursor.column), (3, 39));
    assert!(view.cursor.visible);
}

#[test]
fn a_run_keeps_its_looks() {
    let run = first_run("\x1b[1;2;3;7;8;9;31;48;2;1;2;3;4:3;58;5;9mx");

    assert_eq!(run.style.foreground, Color::Indexed(1));
    assert_eq!(run.style.background, Color::Rgb(Rgb(1, 2, 3)));
    assert_eq!(run.style.underline, Underline::Curly);
    assert_eq!(run.style.underline_color, Color::Indexed(9));
    let all = [
        Marks::BOLD,
        Marks::DIM,
        Marks::ITALIC,
        Marks::REVERSE,
        Marks::HIDDEN,
        Marks::STRUCK,
    ];
    assert!(all.into_iter().all(|mark| run.style.marks.has(mark)));
    let underlines = [
        ("4", Underline::Single),
        ("4:2", Underline::Double),
        ("4:4", Underline::Dotted),
        ("4:5", Underline::Dashed),
        ("4;24", Underline::None),
    ];
    for (number, underline) in underlines {
        assert_eq!(
            first_run(&format!("\x1b[{number}mx")).style.underline,
            underline
        );
    }
}

#[test]
fn a_program_can_change_colors_for_itself() {
    assert_eq!(
        first_run("\x1b]4;1;#010203\x07\x1b[31mx").style.foreground,
        Color::Rgb(Rgb(1, 2, 3))
    );
    assert_eq!(
        first_run("\x1b]11;#010203\x07x").style.background,
        Color::Rgb(Rgb(1, 2, 3))
    );
}

#[test]
fn a_link_belongs_to_its_text() {
    let view = after("a\x1b]8;;https://example.com/1\x07b\x1b]8;;file:///etc\x07c").view();

    let links: Vec<_> = view.rows[0]
        .runs
        .iter()
        .map(|run| view.links.get(run.link?))
        .collect();
    assert_eq!(links, [None, Some("https://example.com/1"), None]);
}

#[test]
fn half_a_wide_character_is_a_blank() {
    let cut = |sequence: &str| {
        let view = after(format!("世界\x1b[1;2H{sequence}")).view();
        assert!(view.rows[0].width() <= 40);
        view.rows[0].text()
    };

    assert_eq!(cut("x"), " x界");
    assert_eq!(cut("\x1b[X"), "  界");
    assert_eq!(cut("\x1b[P"), " 界");
    assert_eq!(cut("\x1b[@"), "   界");
}

#[test]
fn emoji_have_the_width_that_the_emulator_gave_them() {
    let view = after("👩\u{200d}👧x").view();

    let run = &view.rows[0].runs[0];
    assert_eq!(run.width, 5);
    assert_eq!(run.cells().map(|(_, width)| width).sum::<u16>(), 5);
    assert_eq!(view.cursor.column, 5);
}

#[test]
fn a_long_line_wraps_and_says_so() {
    let view = after("x".repeat(45)).view();

    assert_eq!((view.rows[0].width(), view.rows[1].width()), (40, 5));
    assert!(view.rows[0].wraps && !view.rows[1].wraps);
}

#[test]
fn the_view_tells_the_title_until_a_reset() {
    let mut screen = after("\x1b]0;first\x07\x1b[22t\x1b]2;second\x07");
    assert_eq!(screen.view().title, "second");
    screen.feed(b"\x1b[23t");
    assert_eq!(screen.view().title, "first");
    screen.feed(b"\x1bc");
    assert_eq!(screen.view().title, "");
    screen.feed(b"\x1b]2;x\x07\x1b[22t\x1b[23t");
    assert_eq!(screen.view().title, "x");
}

#[test]
fn the_cursor_has_a_shape() {
    let shape = |sequence: &str| {
        let cursor = after(sequence).view().cursor;
        (cursor.shape, cursor.blinks, cursor.visible)
    };

    assert_eq!(shape("\x1b[2 q"), (CursorShape::Block, false, true));
    assert_eq!(shape("\x1b[3 q"), (CursorShape::Underline, true, true));
    assert_eq!(shape("\x1b[6 q\x1b[?25l"), (CursorShape::Bar, false, false));
}

#[test]
fn the_modes_of_the_program_are_known() {
    let modes = after("\x1b[?1;1002;1004;1006;1049;2004h\x1b=\x1b[20h\x1b[>5u").modes();

    let expected = Modes {
        application_cursor: true,
        application_keypad: true,
        new_line: true,
        paste_marks: true,
        focus: true,
        alternate_screen: true,
        wheel_as_arrows: true,
        mouse: MouseEvents::ClicksAndDrags,
        mouse_format: MouseFormat::Digits,
        keyboard: 5,
    };
    assert_eq!(modes, expected);
    let mouse = |sequence: &str| {
        let modes = after(sequence).modes();
        (modes.mouse, modes.mouse_format)
    };
    let clicks = (MouseEvents::Clicks, MouseFormat::Bytes);
    assert_eq!(mouse("\x1b[?1000h"), clicks);
    let all = (MouseEvents::All, MouseFormat::Characters);
    assert_eq!(mouse("\x1b[?1003;1005h"), all);
    assert_eq!(mouse(""), (MouseEvents::None, MouseFormat::Bytes));
}

#[test]
fn a_new_program_finds_the_input_as_at_the_start() {
    let mut screen = after("text\x1b[?1;1003;1004;1006;2004h\x1b[?1007l\x1b=\x1b[20h\x1b[>5u");

    screen.reset_input();

    assert_eq!(screen.modes(), after("").modes());
    assert_eq!(texts(&screen.view().rows)[0], "text");
}

#[test]
fn a_new_program_does_not_continue_the_sequence_of_the_old() {
    for unfinished in ["\x1b]2;never finished", "\x1b_", "\x1b[3", "\x1b", "\u{e4}"] {
        let bytes = unfinished.as_bytes();
        let cut = if unfinished == "\u{e4}" {
            &bytes[..1]
        } else {
            bytes
        };
        let mut screen = after(cut);
        screen.reset_input();
        screen.feed(b"$ hello");

        assert_eq!(screen.view().rows[0].text(), "$ hello", "{unfinished:?}");
        assert_eq!(screen.view().title, "");
    }
}

#[test]
fn an_update_is_shown_when_it_is_complete() {
    let mut screen = after("old");
    assert_eq!(screen.open_update(), None);

    screen.feed(b"\x1b[?2026h\rnew");
    assert_eq!(texts(&screen.view().rows)[0], "old");
    assert_eq!(screen.open_update(), Some(1));

    screen.feed(b"er\x1b[?2026l");
    assert_eq!(texts(&screen.view().rows)[0], "newer");
    assert_eq!(screen.open_update(), None);

    screen.feed(b"\x1b[?2026h\rnewest\x1b[?2026l");
    assert_eq!(texts(&screen.view().rows)[0], "newest");
    assert_eq!(screen.open_update(), None);

    screen.feed(b"\x1b[?2026h\x1b[?2026h");
    assert_eq!(screen.open_update(), Some(3));
}

#[test]
fn an_update_without_an_end_can_be_shown() {
    let mut screen = after("old\x1b[?2026h\rnew");

    screen.end_update();

    assert_eq!(texts(&screen.view().rows)[0], "new");
    screen.feed(b"er");
    assert_eq!(texts(&screen.view().rows)[0], "newer");
}

#[test]
fn a_new_size_or_a_reset_ends_an_update() {
    let mut screen = after("old\x1b[?2026h\rnew");
    screen.resize(size(50, 5));
    assert_eq!(texts(&screen.view().rows), ["new", "", "", "", ""]);

    screen.feed(b"\x1b[?2026h\x1bc");
    assert_eq!(texts(&screen.view().rows), ["", "", "", "", ""]);
}

#[test]
fn history_comes_in_pages_from_the_newest() {
    let lines: Vec<_> = (1..=10).map(|line| format!("line {line}")).collect();
    let mut screen = after(lines.join("\r\n"));

    assert_eq!(texts(&screen.view().rows), lines[6..]);
    assert_eq!(screen.history_len(), 6);
    assert_eq!(texts(&screen.history(6, 2).rows), lines[4..6]);
    assert_eq!(texts(&screen.history(4, 100).rows), lines[..4]);
    assert_eq!(texts(&screen.history(0, 5).rows), [""; 0]);
    let all = screen.history(u64::MAX, usize::MAX);
    assert_eq!((all.first, texts(&all.rows)), (0, lines));
}

#[test]
fn history_is_limited_and_missing_on_the_alternate_screen() {
    let mut screen = after("x\r\n".repeat(1_000));
    assert_eq!(screen.history_len(), 100);

    screen.feed(b"\x1b[?1049h");
    assert_eq!(screen.history_len(), 0);
    screen.feed(b"\x1b[?1049l");
    assert_eq!(screen.history_len(), 100);
}

#[test]
fn a_page_says_whether_there_is_more() {
    let mut screen = after("x\r\n".repeat(13));
    let more = |screen: &mut Screen, before, count| screen.history(before, count).more;

    assert_eq!(screen.history_len(), 10);
    assert!(more(&mut screen, 10, 9) && more(&mut screen, 5, 0));
    assert!(!more(&mut screen, 10, 10) && !more(&mut screen, 4, usize::MAX));
    assert!(!more(&mut screen, 0, 1));
}

#[test]
fn a_new_size_wraps_the_text_again() {
    let mut screen = screen(80, 4);
    let (first, second) = ("a".repeat(40), "b".repeat(40));
    screen.feed(format!("{first}{second}").as_bytes());
    screen.resize(size(40, 4));

    assert_eq!(texts(&above(&mut screen, 1).rows), [first]);
    assert_eq!(texts(&screen.view().rows), [&second, "", "", ""]);
}

#[test]
fn any_size_is_brought_within_limits() {
    let mut screen = screen(0, 0);
    screen.feed("世界".as_bytes());
    assert_eq!(screen.view().size, size(1, 1));
    assert_eq!(screen.program_size(), size(40, 4));

    screen.resize(size(u16::MAX, u16::MAX));
    assert_eq!(screen.view().size, size(1_000, 300));
    assert_eq!(screen.program_size(), size(500, 200));
}

#[test]
fn a_small_window_shows_the_part_around_the_cursor() {
    let mut screen = screen(10, 2);
    assert_eq!(
        screen.feed(b"\x1b[18t"),
        [Effect::Answer(b"\x1b[8;4;40t".into())]
    );

    screen.feed(b"0123456789abcdefghij\r\nsecond\r\nthird\x1b[H");
    let view = screen.view();
    assert_eq!(texts(&view.rows), ["0123456789", "second"]);
    assert_eq!((view.cursor.row, view.cursor.column), (0, 0));

    screen.feed(b"\x1b[3;15H");
    let view = screen.view();
    assert_eq!(texts(&view.rows), ["d", ""]);
    assert_eq!((view.cursor.row, view.cursor.column), (1, 9));
    assert_eq!(screen.history(0, 9), Page::default());
}

#[test]
fn a_click_in_a_small_window_lands_where_the_user_sees_it() {
    let click = |column, row| MouseInput {
        action: MouseAction::Press(Button::Left),
        column,
        row,
        held: Held::default(),
    };
    let mut screen = screen(10, 2);
    assert_eq!(screen.mouse(click(0, 0)), None);
    screen.feed(b"\x1b[?1000;1006h\x1b[3;15H");
    let place = |screen: &Screen, column, row| {
        let bytes = screen.mouse(click(column, row)).expect("bytes");
        String::from_utf8(bytes).expect("text")
    };

    assert_eq!(place(&screen, 0, 0), "\x1b[<0;6;2M");
    assert_eq!(place(&screen, 99, 99), "\x1b[<0;15;3M");
    // The user still sees the part from before the update.
    screen.feed(b"\x1b[?2026h\x1b[H");
    assert_eq!(place(&screen, 0, 0), "\x1b[<0;6;2M");
    screen.end_update();
    assert_eq!(place(&screen, 0, 0), "\x1b[<0;1;1M");
}

#[test]
fn a_wide_character_at_the_edge_of_a_small_window_is_a_blank() {
    let mut screen = screen(3, 1);
    screen.feed("世界人口\x1b[1;5H".as_bytes());

    // One half of the first, the second, and one half of the third.
    assert_eq!(texts(&screen.view().rows), ["界"]);
    screen.feed(b"\x1b[1;4H");
    assert_eq!(texts(&screen.view().rows), [" 界"]);
}

#[test]
fn a_screen_can_move_to_another_thread() {
    let moved = std::thread::spawn(|| after("text").view().rows[0].text());

    let mut screen = after("text");
    let here = std::thread::spawn(move || screen.view().rows[0].text());
    assert_eq!(moved.join().ok(), here.join().ok());
}
