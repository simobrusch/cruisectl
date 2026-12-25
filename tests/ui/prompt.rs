//! Typing commands and filters.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use cruisectl::ui::command;

use super::support::*;

fn bottom(ui: &Ui) -> String {
    ui.bottom().trim().to_string()
}

#[test]
fn tab_completes_a_command() {
    let mut ui = Ui::demo();
    ui.keys(":bo");
    ui.key(TAB);

    assert_eq!(bottom(&ui), ":board");
    ui.key(ENTER);
    assert!(ui.shows("In Review 3"));
}

#[test]
fn tab_goes_through_all_matches_and_starts_over() {
    let mut ui = Ui::demo();
    ui.keys(":b");
    let shown: Vec<_> = (0..3)
        .map(|_| {
            ui.key(TAB);
            let line = bottom(&ui);
            line.split_whitespace().next().unwrap_or("").to_string()
        })
        .collect();

    assert_eq!(shown, [":backlog", ":board", ":backlog"]);
}

#[test]
fn typing_after_a_completion_starts_a_new_one() {
    let mut ui = Ui::demo();
    ui.keys(":b");
    ui.key(TAB);
    for _ in 0.."acklog".len() {
        ui.key(BACKSPACE);
    }
    ui.keys("o");
    ui.key(TAB);

    assert_eq!(bottom(&ui), ":board");
}

#[test]
fn matching_commands_are_shown_while_typing() {
    let mut ui = Ui::demo();
    ui.keys(":b");

    let line = bottom(&ui);
    assert!(line.contains("backlog"), "{line}");
    assert!(line.contains("board"), "{line}");
}

#[test]
fn an_empty_prompt_lists_every_command_in_full() {
    let mut ui = Ui::demo();
    ui.size = (120, 24);
    ui.keys(":");

    let line = bottom(&ui);
    let shown: Vec<_> = line.split_whitespace().skip(1).collect();
    let mut all = command::complete("");
    // ":q" is enough to find one, and "?" is always at the top for the other.
    all.retain(|name| !["help", "quit"].contains(name));
    assert_eq!(shown, all);
}

#[test]
fn tab_without_a_match_changes_nothing() {
    let mut ui = Ui::demo();
    ui.keys(":zzz");
    ui.key(TAB);

    assert_eq!(bottom(&ui), ":zzz");
}

#[test]
fn esc_leaves_the_prompt_without_running_it() {
    let mut ui = Ui::demo();
    ui.keys(":q");

    assert_eq!(ui.key(ESC), []);
    assert_eq!(bottom(&ui), "");
}

#[test]
fn backspace_removes_whole_characters_and_then_leaves() {
    let mut ui = Ui::probes();
    ui.app.on_key(KeyEvent::from(KeyCode::Char('/')), now());
    ui.app.on_paste("ae\u{301}");
    ui.key(BACKSPACE);

    assert!(ui.shows("filter=<a>"), "{}", ui.text());
    ui.key(BACKSPACE);
    ui.key(BACKSPACE);
    ui.keys("j");
    assert!(ui.shows("cursor=1"), "{}", ui.text());
}

#[test]
fn an_empty_command_does_nothing() {
    let mut ui = Ui::demo();

    assert_eq!(ui.command(":"), []);
    assert_eq!(bottom(&ui), "");
}

#[test]
fn an_unknown_command_is_explained() {
    let mut ui = Ui::demo();
    ui.command(":foo");

    assert_eq!(bottom(&ui), "Unknown command \"foo\". Press ? for help.");
}

#[test]
fn a_command_that_comes_later_says_so() {
    let mut ui = Ui::demo();
    ui.command(":report");

    assert_eq!(bottom(&ui), "\":report\" isn't available yet.");
}

#[test]
fn every_character_is_text_in_a_prompt() {
    let mut ui = Ui::probes();
    ui.keys("/j?:q");
    assert!(ui.shows("filter=<j?:q>"), "{}", ui.text());

    // AltGr arrives as Ctrl+Alt, and Shift may come with a lowercase letter.
    let alt_gr = KeyModifiers::CONTROL | KeyModifiers::ALT;
    ui.app
        .on_key(KeyEvent::new(KeyCode::Char('@'), alt_gr), now());
    ui.app.on_key(
        KeyEvent::new(KeyCode::Char('a'), KeyModifiers::SHIFT),
        now(),
    );
    ui.ctrl('d');
    assert!(ui.shows("filter=<j?:q@A>"), "{}", ui.text());
    assert!(ui.shows("cursor=0"));
}

#[test]
fn a_filter_works_while_typing_and_enter_keeps_it() {
    let mut ui = Ui::probes();
    ui.keys("/we");
    assert!(ui.shows("filter=<we>"));

    ui.key(ENTER);
    ui.keys("j");
    assert!(ui.shows("filter=<we>"));
    assert!(ui.shows("cursor=1"));
}

#[test]
fn esc_clears_the_filter() {
    let mut ui = Ui::probes();
    ui.keys("/we");
    ui.key(ENTER);
    ui.keys("/");
    ui.key(ESC);

    assert!(ui.shows("filter=<>"), "{}", ui.text());
}

#[test]
fn pasted_text_is_cleaned_and_in_one_line() {
    let mut ui = Ui::probes();
    ui.keys("/a");
    ui.app.on_paste("b\x1b[2J\nc\u{202e}\n");

    assert!(ui.shows("filter=<ab[2J c>"), "{}", ui.text());
    assert!(bottom(&ui).starts_with("/ab[2J c"), "{}", bottom(&ui));
}

#[test]
fn a_paste_never_runs_a_command_or_a_key() {
    let mut ui = Ui::probes();
    ui.app.on_paste("jj");
    assert!(ui.shows("cursor=0"));

    ui.keys(":");
    ui.app.on_paste("board\n");
    assert_eq!(bottom(&ui), ":board");
}

#[test]
fn long_input_keeps_its_end_in_view() {
    let mut ui = Ui::probes();
    ui.keys("/");
    ui.app.on_paste(&"日本語 ".repeat(40));
    ui.keys("end");

    assert!(ui.bottom().contains("end"), "{}", ui.bottom());
}

fn press_all(ui: &mut Ui, keys: &[KeyCode]) {
    for key in keys {
        ui.key(*key);
    }
}

/// The filter of the probe screen, which shows what the prompt holds.
fn filter(ui: &Ui) -> String {
    let text = ui.text();
    let rest = text.split("filter=<").nth(1).unwrap_or_default();
    rest.split('>').next().unwrap_or_default().to_string()
}

#[test]
fn the_arrows_move_in_the_text() {
    let mut ui = Ui::probes();
    ui.keys("/bcd");
    press_all(&mut ui, &[KeyCode::Left; 9]);
    ui.keys("a");
    assert_eq!(filter(&ui), "abcd");

    press_all(&mut ui, &[KeyCode::Right, BACKSPACE]);
    ui.app.on_paste("e\u{301}");
    assert_eq!(filter(&ui), "ae\u{301}cd");
    press_all(&mut ui, &[KeyCode::Left, BACKSPACE, BACKSPACE]);
    assert_eq!(filter(&ui), "e\u{301}cd", "it stays open at the start");
    press_all(&mut ui, &[KeyCode::Right; 9]);
    ui.keys("!");
    assert_eq!(filter(&ui), "e\u{301}cd!");
}

#[test]
fn ctrl_w_and_ctrl_u_delete_before_the_cursor() {
    let mut ui = Ui::probes();
    ui.keys("/one two  three ");
    ui.ctrl('w');
    assert_eq!(filter(&ui), "one two  ");
    ui.key(KeyCode::Left);
    ui.ctrl('w');
    assert_eq!(filter(&ui), "one  ");
    ui.ctrl('u');
    assert_eq!(filter(&ui), " ");
    for key in ['u', 'w'] {
        ui.ctrl(key);
        assert_eq!(filter(&ui), " ", "nothing is left before the cursor");
    }
}

#[test]
fn the_cursor_stays_in_view_in_a_long_text() {
    let mut ui = Ui::probes();
    ui.keys("/start");
    ui.app.on_paste(&" 日本語".repeat(40));
    assert!(!ui.bottom().contains("start"));

    press_all(&mut ui, &[KeyCode::Left; 200]);
    assert!(ui.bottom().contains("/start 日"), "{}", ui.bottom());
}

#[test]
fn up_and_down_bring_back_what_was_typed() {
    let mut ui = Ui::probes();
    for text in ["/one", "/two", "/two", "/ "] {
        ui.keys(text);
        ui.key(ENTER);
    }
    ui.command(":nope");

    ui.keys("/dra");
    ui.key(KeyCode::Up);
    assert_eq!(filter(&ui), "two");
    press_all(&mut ui, &[KeyCode::Up; 3]);
    assert_eq!(filter(&ui), "one", "commands have a history of their own");
    ui.key(KeyCode::Down);
    assert_eq!(filter(&ui), "two");
    press_all(&mut ui, &[KeyCode::Down; 2]);
    assert_eq!(filter(&ui), "dra");
    ui.key(ESC);

    ui.keys(":");
    ui.key(KeyCode::Up);
    assert!(ui.bottom().starts_with(" :nope"), "{}", ui.bottom());
}
