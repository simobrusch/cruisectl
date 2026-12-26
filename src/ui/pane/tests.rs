use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::layout::Rect;

use super::mouse::Pointed;
use super::*;
use crate::terminal::{MouseAction, Screen};
use crate::ui::theme::Theme;

mod selecting;

const SIZE: Size = Size {
    columns: 40,
    rows: 6,
};
/// Where the pane is in the window.
const AREA: Rect = Rect::new(2, 3, 40, 6);
const NOW: Timestamp = Timestamp::UNIX_EPOCH;

/// A pane of a program with this output, open and drawn once.
fn open(output: &str) -> (Screen, Pane) {
    let mut screen = Screen::new(SIZE, 5_000);
    screen.feed(output.replace('\n', "\r\n").as_bytes());
    let mut pane = Pane::new(Uuid::max(), SIZE);
    let told = pane.on_tick(true, NOW);
    assert!(matches!(told[..], [ToEngine::Open { .. }]), "{told:?}");
    show(&mut screen, &mut pane);
    (screen, pane)
}

fn show(screen: &mut Screen, pane: &mut Pane) {
    pane.on_view(true, screen.view().changes_since(&View::default()));
}

/// Everything in a window of 44x10, as text.
fn drawn(pane: &Pane) -> String {
    let mut terminal = Terminal::new(TestBackend::new(44, 10)).expect("a terminal");
    let draw =
        |frame: &mut ratatui::Frame| pane.draw(frame, AREA, Theme::default(), true, Rect::ZERO);
    terminal.draw(draw).expect("draw");
    terminal.backend().to_string()
}

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::from(code)
}

fn many(lines: usize) -> String {
    (1..=lines).map(|line| format!("line {line}\n")).collect()
}

fn mouse(pane: &mut Pane, kind: MouseEventKind, (column, row): (u16, u16)) -> Pointed {
    let event = MouseEvent {
        kind,
        column: AREA.x + column,
        row: AREA.y + row,
        modifiers: KeyModifiers::NONE,
    };
    pane.on_mouse(event, AREA)
}

const DOWN: MouseEventKind = MouseEventKind::Down(MouseButton::Left);
const DRAG: MouseEventKind = MouseEventKind::Drag(MouseButton::Left);
const UP: MouseEventKind = MouseEventKind::Up(MouseButton::Left);

fn typed(told: &[ToEngine]) -> String {
    let key = |message: &ToEngine| match message {
        ToEngine::Input {
            input: Input::Key(key),
            ..
        } => match key.name {
            crate::terminal::KeyName::Character(c) => c,
            _ => '?',
        },
        _ => '!',
    };
    told.iter().map(key).collect()
}

/// The user types as soon as the shell was asked for.
#[test]
fn keys_before_the_shell_is_there_arrive_in_order() {
    let mut pane = Pane::starting(7, SIZE);
    for c in "ls".chars() {
        assert!(pane.on_key(key(KeyCode::Char(c)), false, NOW).is_empty());
    }
    assert!(pane.on_tick(true, NOW).is_empty(), "nobody to tell yet");

    assert!(!pane.has_started(6, Uuid::max()), "another shell");
    assert!(pane.has_started(7, Uuid::max()));
    let told = pane.on_tick(false, NOW);
    assert!(matches!(told[0], ToEngine::Open { .. }));
    assert_eq!(typed(&told[1..]), "ls");
    assert_eq!(
        typed(&pane.on_key(key(KeyCode::Char('x')), false, NOW)),
        "x"
    );
}

#[test]
fn another_size_is_told_once() {
    let (_, mut pane) = open("one");
    pane.size.set(Size {
        columns: 100,
        rows: 30,
    });

    let told = pane.on_tick(false, NOW);
    assert!(matches!(told[..], [ToEngine::Resize { size, .. }] if size.columns == 100));
    assert!(pane.on_tick(false, NOW).is_empty());
}

#[test]
fn the_program_knows_whether_the_user_looks_at_it() {
    let (_, mut pane) = open("one");
    let focus = |told: Vec<ToEngine>| match told[..] {
        [
            ToEngine::Input {
                input: Input::Focus(has_focus),
                ..
            },
        ] => Some(has_focus),
        _ => None,
    };
    assert_eq!(focus(pane.on_tick(true, NOW)), None);
    pane.begin_typing();
    assert_eq!(focus(pane.on_tick(true, NOW)), Some(true));
    assert_eq!(focus(pane.on_tick(true, NOW)), None);
    assert_eq!(focus(pane.on_tick(false, NOW)), Some(false));
}

#[test]
fn it_draws_only_in_its_area() {
    let wide = "日".repeat(200);
    let (_, pane) = open(&format!("{wide}\n{}\x1b[99;99Hend", "x".repeat(500)));

    let text = drawn(&pane);

    for (number, line) in text.lines().enumerate() {
        let line: Vec<char> = line.trim_matches('"').chars().collect();
        assert!(line.starts_with(&[' ', ' ']), "{number}: {text}");
        if !(3..9).contains(&number) {
            assert!(line.iter().all(|c| *c == ' '), "{number}: {text}");
        }
    }
}

/// The user reads, and the program writes on.
#[test]
fn reading_stands_still_and_typing_is_live_again() {
    let (mut screen, mut pane) = open(&many(50));
    assert_eq!(pane.on_cmd(Cmd::MoveUp), Wish::Say(""));
    let before = drawn(&pane);

    screen.feed(many(9).as_bytes());
    show(&mut screen, &mut pane);
    assert_eq!(drawn(&pane), before);
    let told = pane.on_tick(false, NOW);
    assert!(matches!(told[..], [ToEngine::History { before: 45, .. }]));

    pane.begin_typing();
    assert!(!pane.is_reading());
    assert_ne!(drawn(&pane), before);
}

#[test]
fn esc_goes_back_step_by_step() {
    let (_, mut pane) = open(&many(3));
    pane.set_search("line");
    pane.keep_search();
    pane.on_cmd(Cmd::Select);

    let mut steps = 0;
    while pane.on_cmd(Cmd::Back) != Wish::Close {
        steps += 1;
    }
    assert_eq!(steps, 3, "the selection, the search and the past");
    assert_eq!(pane.on_cmd(Cmd::Back), Wish::Close);
}

#[test]
fn a_command_without_effect_leaves_the_view_live() {
    let (_, mut pane) = open(&many(3));
    assert_eq!(pane.on_cmd(Cmd::RankUp), Wish::Nothing);
    assert_eq!(pane.on_cmd(Cmd::Browser), Wish::Say(NO_LINK));
    assert_eq!(pane.on_cmd(Cmd::Copy), Wish::Copy(String::new()));
    assert!(!pane.is_reading());
}

#[test]
fn a_drag_selects_and_takes_the_keys_from_the_program() {
    let (_, mut pane) = open("one two\nthree");
    pane.begin_typing();

    mouse(&mut pane, DOWN, (4, 0));
    assert!(pane.is_typing(), "a click changes nothing yet");
    mouse(&mut pane, DRAG, (2, 1));
    mouse(&mut pane, UP, (2, 1));

    assert!(!pane.is_typing());
    assert_eq!(pane.on_cmd(Cmd::Copy), Wish::Copy("two\nthr".into()));
}

#[test]
fn a_program_that_asked_gets_the_mouse_while_typing() {
    let (_, mut pane) = open("\x1b[?1000;1006hmenu");
    let sent = |pointed| match pointed {
        Pointed::Sent(told) => match told[..] {
            [
                ToEngine::Input {
                    input: Input::Mouse(input),
                    ..
                },
            ] => Some((input.action, input.column, input.row)),
            _ => None,
        },
        _ => None,
    };
    let left = crate::terminal::Button::Left;
    assert_eq!(sent(mouse(&mut pane, DOWN, (1, 0))), None, "navigation");
    mouse(&mut pane, UP, (1, 0));

    pane.begin_typing();
    let press = Some((MouseAction::Press(left), 1, 0));
    assert_eq!(sent(mouse(&mut pane, DOWN, (1, 0))), press);
    // It gets the end as well, wherever that is and whatever mode it is.
    pane.leave_typing();
    let release = Some((MouseAction::Release(left), 39, 5));
    assert_eq!(sent(mouse(&mut pane, UP, (90, 90))), release);
    assert!(!pane.has_pointer(UP));
}

#[test]
fn shift_is_for_the_terminal_around_us() {
    let (_, mut pane) = open("\x1b[?1000;1006hmenu");
    pane.begin_typing();
    let event = MouseEvent {
        kind: DOWN,
        column: AREA.x,
        row: AREA.y,
        modifiers: KeyModifiers::SHIFT,
    };
    assert_eq!(pane.on_mouse(event, AREA), Pointed::Wish(Wish::Say("")));
    assert!(!pane.has_pointer(UP));
}

#[test]
fn the_wheel_reads_older_lines_and_comes_back() {
    let (_, mut pane) = open(&many(5));
    pane.begin_typing();
    let up = MouseEventKind::ScrollUp;
    let down = MouseEventKind::ScrollDown;

    mouse(&mut pane, down, (1, 1));
    assert!(!pane.is_reading(), "it is at the end already");
    mouse(&mut pane, up, (1, 1));
    assert!(pane.is_reading() && pane.is_typing());
    mouse(&mut pane, down, (1, 1));
    assert!(!pane.is_reading());

    // An editor scrolls itself.
    let (_, mut pane) = open("\x1b[?1049h\x1b[?1007heditor");
    assert!(matches!(mouse(&mut pane, up, (1, 1)), Pointed::Sent(told) if told.len() == 1));
}

#[test]
fn a_click_on_a_link_asks_for_it() {
    let link = "\x1b]8;;https://shop.example/a\x1b\\here\x1b]8;;\x1b\\";
    let (_, mut pane) = open(link);
    mouse(&mut pane, DOWN, (1, 0));
    let wish = mouse(&mut pane, UP, (1, 0));

    let address = "https://shop.example/a".to_string();
    assert_eq!(wish, Pointed::Wish(Wish::Link(address)));
    assert!(!pane.is_reading());
}

#[test]
fn after_a_lost_connection_it_opens_again() {
    let (_, mut pane) = open("one");
    pane.on_cmd(Cmd::MoveUp);
    pane.on_tick(false, NOW);

    pane.on_lost();

    let told = pane.on_tick(false, NOW);
    assert!(matches!(told[0], ToEngine::Open { .. }), "{told:?}");
}

/// Holds back the first half of the way out.
fn hold(pane: &mut Pane) {
    pane.begin_typing();
    let ctrl = KeyEvent::new(KeyCode::Char('\\'), KeyModifiers::CONTROL);
    assert!(pane.on_key(ctrl, false, NOW).is_empty());
}

/// The program sees the keys and the text in the order of the user.
#[test]
fn a_key_that_was_held_back_comes_before_a_paste() {
    let (_, mut pane) = open("$ ");
    hold(&mut pane);
    assert_eq!(typed(&pane.paste(1, "text".into(), false)), "\\!");
}

#[test]
fn a_key_that_was_held_back_comes_before_a_click() {
    let (_, mut pane) = open("\x1b[?1000;1006hmenu");
    hold(&mut pane);
    let Pointed::Sent(told) = mouse(&mut pane, DOWN, (1, 0)) else {
        panic!("the program wants it");
    };
    assert_eq!(typed(&told), "\\!");
}

/// Another client can decide about the size, and then all lines are others.
/// The engine refused something else, and shows that the program still runs.
#[test]
fn a_view_brings_an_ended_terminal_back() {
    let (mut screen, mut pane) = open("one");
    pane.begin_typing();
    pane.on_end();
    assert!(pane.has_ended());
    assert_eq!(typed(&pane.on_key(key(KeyCode::Char('x')), false, NOW)), "");

    show(&mut screen, &mut pane);
    assert!(!pane.has_ended());
    pane.begin_typing();
    assert_eq!(
        typed(&pane.on_key(key(KeyCode::Char('x')), false, NOW)),
        "x"
    );
}

#[test]
fn a_view_of_another_width_ends_the_reading() {
    let (mut screen, mut pane) = open(&many(50));
    pane.on_cmd(Cmd::MoveUp);
    screen.resize(Size {
        columns: 30,
        rows: 6,
    });
    show(&mut screen, &mut pane);
    assert!(!pane.is_reading());
}

#[test]
fn two_buttons_end_one_by_one() {
    let (_, mut pane) = open("\x1b[?1002;1006hmenu");
    pane.begin_typing();
    let right = MouseButton::Right;
    let is_sent = |pointed| matches!(pointed, Pointed::Sent(_));
    assert!(is_sent(mouse(&mut pane, DOWN, (1, 0))));
    assert!(is_sent(mouse(
        &mut pane,
        MouseEventKind::Down(right),
        (1, 0)
    )));
    pane.leave_typing();

    assert!(is_sent(mouse(&mut pane, UP, (1, 0))));
    assert!(is_sent(mouse(
        &mut pane,
        MouseEventKind::Drag(right),
        (2, 0)
    )));
    assert!(is_sent(mouse(&mut pane, MouseEventKind::Up(right), (2, 0))));
    assert!(!is_sent(mouse(&mut pane, DRAG, (3, 0))));
}

/// Some terminals lose it, such as when the window closes a menu.
#[test]
fn a_lost_release_gives_the_program_nothing_more() {
    let (_, mut pane) = open("\x1b[?1002;1006hmenu");
    pane.begin_typing();
    mouse(&mut pane, DOWN, (1, 0));
    pane.leave_typing();

    let is_sent = |pointed| matches!(pointed, Pointed::Sent(_));
    assert!(!is_sent(mouse(&mut pane, MouseEventKind::ScrollUp, (1, 0))));
    assert!(!is_sent(mouse(&mut pane, DOWN, (1, 0))));
    assert!(!is_sent(mouse(&mut pane, DRAG, (3, 0))));
}

/// A shell that never starts must not collect everything that is typed.
#[test]
fn what_waits_for_a_shell_has_a_limit() {
    let mut pane = Pane::starting(7, SIZE);
    for _ in 0..5_000 {
        pane.on_key(key(KeyCode::Char('x')), false, NOW);
    }
    pane.paste(1, "late".into(), false);
    pane.has_started(7, Uuid::max());

    let told = pane.on_tick(true, NOW);
    assert!((500..5_000).contains(&told.len()), "{}", told.len());
    let is_late = |message: &ToEngine| {
        matches!(
            message,
            ToEngine::Input {
                input: Input::Paste { .. },
                ..
            }
        )
    };
    assert!(!told.iter().any(is_late), "nothing is left out in between");
}
