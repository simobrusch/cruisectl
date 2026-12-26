//! Messages that are longer than a row.

use crossterm::event::MouseEventKind;
use cruisectl::domain::Snapshot;
use cruisectl::protocol::{ActionOutcome, Signal, ToEngine, ToUi};
use ratatui::Terminal;
use ratatui::backend::{Backend, TestBackend};

use super::lists::*;
use super::split_support::{DRAG, LARGE, SMALL, Split, UP, with_shells};
use super::support::*;
use super::terminal_support::Running;

/// As long as GitHub's own ones are.
const REFUSAL: &str = "GitHub doesn't let your login do this: Resource not accessible by personal \
                       access token (needs deployments: write). Nothing was changed on GitHub.";

/// The last rows as one text.
fn last(ui: &Ui, rows: usize) -> String {
    let lines = ui.lines();
    let rows = lines[lines.len() - rows..].iter();
    let words: Vec<&str> = rows.flat_map(|row| row.split_whitespace()).collect();
    words.join(" ")
}

/// With two changes that have no answer yet, 1 and 2.
fn waiting(size: (u16, u16)) -> Ui {
    waiting_with(snapshot(), size)
}

fn waiting_with(data: Snapshot, size: (u16, u16)) -> Ui {
    let mut ui = open(":board", data);
    ui.size = (160, 45);
    for story in ["PAY-158", "PAY-155"] {
        ui.click(story);
        assert_eq!(ui.keys("L").len(), 1, "{}", ui.text());
    }
    ui.size = size;
    ui
}

#[test]
fn a_long_refusal_can_be_read_to_its_end() {
    for (size, rows) in [((80, 24), 2), ((110, 30), 2), ((200, 45), 1)] {
        let mut ui = waiting(size);
        let before = ui.text();
        ui.app.on_message(failed(1, REFUSAL));
        assert_eq!(last(&ui, rows), REFUSAL, "{}", ui.text());

        // It goes with the next key, and gives the rows back.
        ui.key(ESC);
        // Only the card is back in its place.
        let same = |text: &str| text.lines().skip(22).map(String::from).collect::<Vec<_>>();
        assert_eq!(same(&ui.text()), same(&before));
    }
}

#[test]
fn a_long_refusal_says_how_many_wait_behind_it() {
    let mut ui = waiting((80, 24));
    ui.app.on_message(failed(1, REFUSAL));
    ui.app.on_message(failed(2, "Try again."));
    assert_eq!(last(&ui, 3), format!("{REFUSAL} (1 more)"));
}

#[test]
fn a_long_message_hides_neither_the_cursor_nor_a_question() {
    let mut ui = open(":backlog", snapshot());
    ui.size = (80, 24);
    ui.keys("G");
    let row = ui.lines()[22].clone();
    assert!(row.contains("PAY-"), "{}", ui.text());
    ui.keys("b");
    ui.app.on_message(failed(1, REFUSAL));
    assert_shows(&ui, &[row.trim_end()]);
    assert_eq!(last(&ui, 2), REFUSAL);

    // The help takes all the room that it gets.
    ui.keys("?");
    let end = ui.lines()[23].clone();
    let mut ui = open(":backlog", snapshot());
    ui.size = (80, 24);
    ui.keys("b?");
    assert_eq!(ui.lines()[23], end);
    ui.app.on_message(failed(1, REFUSAL));
    assert_eq!(last(&ui, 2), REFUSAL, "{}", ui.text());
}

/// Every story of a big move can have a reason of its own.
fn many_reasons() -> String {
    let one = |n| format!("PAY-{n}: Field number {n} is required before it can move there.");
    (100..125).map(one).collect::<Vec<_>>().join(" ")
}

#[test]
fn what_is_cut_says_so_beside_a_long_offer_too() {
    let mut ui = waiting((80, 24));
    let what = format!("PAY-160, PAY-161 to {}", "Sprint ".repeat(20));
    ui.app.on_message(can_undo(1, &what));
    ui.app.on_message(failed(1, &many_reasons()));
    let [text, offer] = [22, 23].map(|row| ui.lines()[row].trim_end().to_string());
    assert!(text.ends_with('…'), "{}", ui.text());
    assert!(offer.starts_with(" u Undo: PAY-160"), "{}", ui.text());

    ui.app.on_message(failed(2, "Try again."));
    let [text, offer] = [22, 23].map(|row| ui.lines()[row].trim_end().to_string());
    assert!(text.ends_with("… (1 more)"), "{}", ui.text());
    assert!(offer.starts_with(" u Undo: PAY-160"), "{}", ui.text());
    assert!(offer.ends_with('…'), "{}", ui.text());
}

/// Wherever a row ends.
#[test]
fn nothing_of_a_long_message_is_lost_at_any_width() {
    let words = [
        "漢字の説明",
        "a",
        "👩‍👩‍👧‍👦",
        "🇨🇭",
        "e\u{301}",
        "wörter",
        "👍🏽",
        "ab\u{202e}c",
        "x\ny",
        "\u{1b}[2J",
    ];
    let squeeze = |text: &str| text.split_whitespace().collect::<String>();
    for seed in 0..12_usize {
        let word = |i: usize| words[(i * 7 + seed * 3 + i * i) % words.len()];
        let text: Vec<&str> = (0..5 + seed * 5).map(word).collect();
        let text = text.join(if seed % 3 == 0 { "" } else { " " });
        for columns in [80, 81, 111] {
            let mut ui = waiting((columns, 24));
            ui.app.on_message(failed(1, &text));
            let wanted = squeeze(&cruisectl::ui::text::clean(&text));
            assert!(squeeze(&ui.text()).ends_with(&wanted), "{}", ui.text());
        }
    }
}

/// As if one could type there.
#[test]
fn the_cursor_of_a_terminal_is_not_within_a_message() {
    let mut split = Split::of(waiting_with(with_shells(1), (80, 24)));
    split.open("alpha");
    split.keys("i");
    split.write("alpha", &"line\r\n".repeat(40));
    let cursor = |split: &Split| {
        let window = TestBackend::new(80, 24);
        let mut terminal = Terminal::new(window).expect("a terminal");
        let drawn = terminal.draw(|frame| split.ui.app.draw(frame, now()));
        drawn.expect("drawn");
        // Without one, it stays in the corner.
        let place = terminal.backend_mut().get_cursor_position();
        place.expect("a place").y
    };
    assert_eq!(cursor(&split), 22);
    split.ui.app.on_message(failed(1, REFUSAL));
    assert_eq!(cursor(&split), 0, "{}", split.ui.text());
}

/// It isn't shown while something is typed there, so nothing makes room for it.
#[test]
fn a_long_message_waits_until_a_command_is_typed() {
    let mut ui = waiting((80, 24));
    ui.keys(":");
    let before = ui.text();
    ui.app.on_message(failed(1, REFUSAL));
    assert_eq!(ui.text(), before);
    ui.key(ESC);
    assert_eq!(last(&ui, 2), REFUSAL, "{}", ui.text());
}

/// Half of the window is enough for one of them.
#[test]
fn an_endless_message_leaves_room_for_the_rest() {
    let mut ui = waiting((80, 24));
    ui.app.on_message(failed(1, &"word ".repeat(1_000)));
    let lines = ui.lines();
    assert!(!lines[11].contains("word word"), "{}", ui.text());
    assert!(lines[12].contains("word word"), "{}", ui.text());
    assert!(lines[23].ends_with('…'), "{}", ui.text());
}

#[test]
fn news_and_problems_of_a_service_can_be_read_to_their_end_too() {
    let mut ui = waiting((80, 24));
    let done = ActionOutcome::Done(REFUSAL.into());
    ui.app.on_message(outcome(1, done));
    assert_eq!(last(&ui, 2), REFUSAL);

    let ui = Ui::showing(Snapshot {
        problems: vec![REFUSAL.into(), "Jira is slow.".into()],
        ..snapshot()
    });
    assert_eq!(last(&ui, 3), format!("{REFUSAL} (1 more)"));
}

/// A program would have to draw everything anew in a smaller pane, twice.
#[test]
fn a_long_message_changes_no_pane() {
    for size in [SMALL, LARGE] {
        let mut split = Split::of(waiting_with(with_shells(2), size));
        split.open("alpha");
        split.window("v");
        split.window("L");
        split.open("bravo");
        let (text, before) = (split.ui.text(), split.size_of("bravo"));
        let long = format!("{REFUSAL} {REFUSAL}");
        split.ui.app.on_message(failed(1, &long));
        split.tick();
        let rows = if size == SMALL { 4 } else { 2 };
        assert_eq!(last(&split.ui, rows), long, "{}", split.ui.text());
        assert_eq!(split.size_of("bravo"), before);

        split.mouse(LEFT, (10, size.1 - 2));
        assert_eq!(split.ui.text(), text);
    }
}

/// It lies over them, and only takes itself away.
#[test]
fn a_click_on_a_long_message_does_not_reach_the_pane_behind_it() {
    for from in [0, 10, 100] {
        let mut split = Split::of(waiting_with(with_shells(2), LARGE));
        split.open("alpha");
        split.window("v");
        split.window("L");
        split.open("bravo");
        for name in ["alpha", "bravo"] {
            let lines: Vec<String> = (0..99).map(|x| format!("{x} ").repeat(50)).collect();
            split.write(name, &lines.join("\r\n"));
            split.write(name, "\x1b[?1000h");
        }
        split.keys("i");
        split.told();
        let told = |split: &mut Split| {
            let is_input = |message: &ToEngine| matches!(message, ToEngine::Input { .. });
            split.told().iter().filter(|x| is_input(x)).count()
        };
        let long = format!("{REFUSAL} {REFUSAL}");
        let text = split.ui.text();
        let place = (from, 43);

        split.ui.app.on_message(failed(1, &long));
        assert_eq!(last(&split.ui, 2), long, "{}", split.ui.text());
        split.mouse(MouseEventKind::ScrollUp, place);
        split.mouse(LEFT, place);
        assert_eq!(told(&mut split), 0);
        assert_eq!(split.ui.text(), text);

        // Now it does.
        split.mouse(LEFT, (100, 43));
        split.mouse(UP, (100, 43));
        assert_ne!(told(&mut split), 0);
    }
}

#[test]
fn a_click_on_a_long_message_opens_nothing_that_lies_behind_it() {
    let mut split = Split::of(waiting_with(with_shells(6), SMALL));
    split.window("v");
    // It says that there is room for only one of them.
    split.ui.app.on_message(failed(2, "No."));
    split.mouse(LEFT, (30, 22));
    let before = split.ui.buffer();
    let (_, row) = split.ui.place_of("/work/flint");
    assert!((12..23).contains(&row), "{}", split.ui.text());

    split.ui.app.on_message(failed(1, &"word ".repeat(1_000)));
    assert!(split.ui.lines()[usize::from(row)].contains("word word"));
    split.mouse(LEFT, (30, row));
    // The selection is only a color.
    assert_eq!(split.ui.buffer(), before);
}

/// It can stay for hours.
#[test]
fn a_long_problem_never_covers_a_program() {
    let data = Snapshot {
        problems: vec![REFUSAL.into()],
        ..with_shells(1)
    };
    let mut split = Split::of(Ui::showing(data));
    split.open("alpha");
    assert!(split.ui.bottom().ends_with('…'), "{}", split.ui.text());
    assert!(split.ui.bottom().contains("GitHub doesn't"));
    assert_eq!(split.ui.text().matches("GitHub doesn't").count(), 1);
}

#[test]
fn a_program_gets_only_one_row_for_its_words() {
    let mut open = Running::open("$ ", (80, 24));
    open.signal(Signal::Attention(REFUSAL.into()));
    open.ui.app.on_tick(now());
    assert!(open.ui.bottom().starts_with(' '), "{}", open.ui.text());
    assert!(open.ui.bottom().contains("GitHub doesn't"));
    assert!(open.ui.bottom().ends_with('…'), "{}", open.ui.text());
}

/// Two shells in folders like these, and what the second one makes us say.
fn said_of(folders: [&str; 2], size: (u16, u16), signals: &[Signal], keys: &str) -> String {
    let mut data = with_shells(2);
    for (shell, folder) in data.shells.iter_mut().zip(folders) {
        shell.folder = format!("/work/{folder}").into();
    }
    let session = data.shells[1].id;
    let mut ui = Ui::showing(data);
    ui.size = size;
    ui.command(":agents");
    for (at, signal) in signals.iter().cloned().enumerate() {
        if at > 0 {
            ui.keys(keys);
        }
        ui.app.on_message(ToUi::Signal { session, signal });
        ui.app.on_tick(now());
    }
    ui.text()
}

#[test]
fn what_a_program_did_can_be_read_behind_a_long_name() {
    let folder = "payment-service-".repeat(5);
    let of = |signals: &[Signal], keys| {
        let text = said_of([&folder, &folder], (80, 24), signals, keys);
        text.lines().last().expect("a row").trim_end().to_string()
    };
    let copy = || Signal::Copy("evil".into());
    for (text, start, end) in [
        (
            of(&[Signal::CopyTooLong], ""),
            " A text of shell in payment-",
            "… 2 is too long to copy.",
        ),
        (
            of(&[copy(), copy()], "nk"),
            " Copied nothing, as you didn't allow it to shell in payment-",
            "… 2.",
        ),
        (
            of(&[copy(), copy()], "yk"),
            " Copied 4 characters for shell in payment-",
            "… 2.",
        ),
        (
            of(&[Signal::Attention("x".repeat(200))], ""),
            " shell in payment-",
            "x…",
        ),
    ] {
        assert!(text.starts_with(start) && text.ends_with(end), "{text}");
    }
}

/// These have no number, because their names differ.
#[test]
fn a_message_says_which_program_it_is_about_as_far_as_there_is_room() {
    let folders = ["customer-notification-web", "customer-notification-api"];
    let long = "x".repeat(200);
    for (signal, size) in [
        (Signal::Attention("Done.".into()), (80, 24)),
        (Signal::CopyTooLong, (80, 24)),
        (Signal::Attention(long), LARGE),
    ] {
        let text = said_of(folders, size, &[signal], "");
        let bottom = text.lines().last().expect("a row");
        assert!(
            bottom.contains("shell in customer-notification-api"),
            "{text}"
        );
    }
}

/// The user says yes to exactly that one.
#[test]
fn the_question_before_a_copy_has_the_full_name() {
    let folder = "payment-service-".repeat(5);
    let copy = Signal::Copy("evil".into());
    let text = said_of([&folder, &folder], LARGE, &[copy], "");
    assert!(text.contains("clipboard"), "{text}");
    let words: String = text.split(['│', '\n', ' ']).collect();
    assert!(words.contains(&format!("shellin{folder}2")), "{text}");
}

/// Else the rows would move away under the pointer.
#[test]
fn a_long_message_waits_until_the_drag_is_over() {
    let mut ui = open(":backlog", snapshot());
    ui.size = LARGE;
    ui.click("PAY-157");
    ui.keys("b");
    let from = ui.place_of("PAY-160");
    let to = ui.place_of("Sprint 42  act");
    ui.mouse(LEFT, from);
    ui.mouse(DRAG, to);
    let before = ui.text();
    ui.app.on_message(failed(1, REFUSAL));
    assert_eq!(ui.text(), before);

    ui.mouse(UP, from);
    assert_eq!(last(&ui, 2), REFUSAL, "{}", ui.text());
}

/// It changes with each move of the pointer.
#[test]
fn what_a_drop_would_do_never_takes_a_second_row() {
    let mut data = with_shells(2);
    for shell in &mut data.shells {
        let folder = format!("{}-{}", shell.folder.display(), "long".repeat(40));
        shell.folder = folder.into();
    }
    let mut split = Split::of(Ui::showing(data));
    split.ui.size = LARGE;
    split.open("alpha");
    split.window("v");
    split.window("L");
    split.open("bravo");
    split.mouse(LEFT, split.title("bravo"));
    split.mouse(DRAG, (10, 20));
    let bottom = split.ui.bottom();
    assert!(bottom.ends_with('…'), "{}", split.ui.text());
    assert!(split.ui.lines()[43].starts_with('╚'), "{}", split.ui.text());
}
