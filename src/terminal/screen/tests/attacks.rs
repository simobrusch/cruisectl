//! Output that harms the emulator, or us, when it is passed on as it is.

use alacritty_terminal::Term;
use alacritty_terminal::event::VoidListener;
use alacritty_terminal::term::Config;
use alacritty_terminal::term::test::TermSize;
use alacritty_terminal::vte::ansi::Processor;

use super::*;

const ACCENT: &str = "\u{301}";

fn accents(row: &Row) -> usize {
    row.text().matches(ACCENT).count()
}

#[test]
fn thousands_of_keyboard_modes_do_not_crash() {
    let mut screen = after("");

    let effects = screen.feed("\x1b[>1u".repeat(5_000).as_bytes());

    assert_eq!(effects, []);
    assert_eq!(screen.modes().keyboard, 1);
    screen.feed(b"\x1b[<32u");
    assert_eq!(screen.modes().keyboard, 0);
}

/// The real crash of version 0.26. If this fails after an update, the emulator
/// is repaired, and this test needs another crash.
fn crash() {
    let config = Config {
        kitty_keyboard: true,
        ..Config::default()
    };
    let mut term = Term::new(config, &TermSize::new(20, 4), VoidListener);
    let mut parser: Processor = Processor::new();
    parser.advance(&mut term, "\x1b[>1u".repeat(5_000).as_bytes());
}

#[test]
fn a_crash_ends_only_this_screen() {
    let mut screen = after("last words");

    screen.guarded(|_, _| crash());

    assert_eq!(texts(&screen.view().rows)[0], "last words");
    assert_eq!(screen.feed(b"\rmore\x1b[c"), [Effect::Broken]);
    assert_eq!(screen.feed(b"\rmore\x1b[c"), []);
    assert_eq!(screen.resize(size(5, 5)), []);
    screen.set_colors(Colors::default());
    screen.end_update();
    assert_eq!(texts(&screen.view().rows)[0], "last words");
    assert_eq!(screen.open_update(), None);
    assert_eq!(screen.history_len(), 0);
    assert_eq!(screen.history(0, 9), Page::default());
    assert_eq!(screen.modes(), Modes::default());
}

#[test]
fn a_crash_while_the_screen_is_read_is_caught_too() {
    let mut screen = after("text\r\n\n\n\n");
    screen.parts.as_mut().expect("parts").emulator.break_down();
    assert_eq!(screen.view(), View::blank(size(40, 4)));
    assert_eq!(screen.feed(b"x"), [Effect::Broken]);

    let mut screen = after("text\r\n\n\n\n");
    screen.parts.as_mut().expect("parts").emulator.break_down();
    assert_eq!(screen.history(1, 1), Page::default());
    assert_eq!(screen.resize(size(50, 5)), [Effect::Broken]);
}

#[test]
fn one_cell_takes_at_most_six_accents() {
    let view = after(format!("e{}", ACCENT.repeat(10_000))).view();

    assert_eq!(accents(&view.rows[0]), 6);
}

#[test]
fn no_detour_brings_more_accents_into_a_cell() {
    let six = ACCENT.repeat(6);
    let detours = [
        // Back to the same cell.
        format!("{six}\x1b[C\x1b[D"),
        // Another character in between.
        format!("{six}\x1b[2;1Hx\x1b[1;2H"),
        // A wide character that has no room and isn't written.
        format!("\x1b[?7l\x1b[1;40H世{six}"),
        // The emulator repeats what it printed last.
        format!("{six}\x1b[65535b"),
        format!("\x1b7{six}\x1b8"),
    ];
    for detour in detours {
        let view = after(format!("e{}", detour.repeat(50))).view();
        for row in &view.rows {
            let mut cells = row.runs.iter().flat_map(Run::cells);
            let fits = |(cell, _): (&str, u16)| cell.matches(ACCENT).count() <= 6;
            assert!(cells.all(fits), "{detour:?}");
        }
    }
}

#[test]
fn accents_reach_their_character() {
    assert_eq!(first_run("e\u{301}x").text, "e\u{301}x");
    assert_eq!(first_run("世\u{301}x").text, "世\u{301}x");
    let full = first_run(&format!("{}e\u{301}", "x".repeat(39)));
    assert_eq!(full.text, format!("{}e\u{301}", "x".repeat(39)));
}

#[test]
fn many_long_links_do_not_pile_up() {
    let mut screen = Screen::new(size(80, 24), 5_000);
    let output: String = (0..3_000)
        .map(|index| format!("\x1b]8;;https://example.com/{index:0>1900}\x07x"))
        .collect();
    screen.feed(output.as_bytes());

    let page = above(&mut screen, 5_000);
    let view = screen.view();
    let newest = view.rows.iter().flat_map(|row| &row.runs).next_back();
    let address = newest
        .and_then(|run| view.links.get(run.link?))
        .expect("a link");
    assert!(address.ends_with("2999"));
    let linked = |row: &Row| row.runs.iter().filter(|run| run.link.is_some()).count();
    let all: usize = page.rows.iter().chain(&view.rows).map(linked).sum();
    assert!(all < 600, "{all} links are kept");
}

#[test]
fn no_control_character_reaches_a_cell() {
    let all: String = (0..=0x2ff).filter_map(char::from_u32).collect();
    let mut screen = after(format!("{all}\x1b[1;1Ha\tb\u{2028}\u{85}\u{202e}c"));

    let view = screen.view();
    let text = texts(&view.rows).concat();
    assert!(!text.contains(char::is_control), "{text:?}");
    assert!(!text.contains('\u{202e}'));
}

#[test]
fn an_open_update_neither_grows_nor_hides_for_ever() {
    let mut screen = after("old\x1b[?2026h");
    for _ in 0..100 {
        screen.feed(&b"\r\nmore text ".repeat(1_000));
    }
    assert_eq!(texts(&screen.view().rows)[0], "old");

    screen.end_update();

    assert_eq!(texts(&screen.view().rows)[3], "more text");
}

#[test]
fn a_joiner_is_only_kept_between_two_emoji() {
    let row = |output: &str| after(output).view().rows[0].text();
    let england = "\u{1f3f4}\u{e0067}\u{e0062}\u{e0065}\u{e006e}\u{e0067}\u{e007f}";

    for text in ["👩\u{200d}👧", "❤\u{fe0f}", "1\u{fe0f}\u{20e3}", england] {
        assert_eq!(row(text), text);
    }
    assert_eq!(row("a\u{200d}b\u{fe0f}c\u{e0067}"), "abc");
    assert_eq!(row("👩\u{200d}"), "👩");
    // The second one is overwritten.
    assert_eq!(row("👩\u{200d}👧\x1b[1;3Hab"), "👩ab");
}
