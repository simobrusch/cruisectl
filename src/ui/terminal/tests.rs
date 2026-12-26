use std::cell::RefCell;
use std::panic;
use std::sync::Mutex;
use std::sync::mpsc;
use std::thread;
use std::time::Instant;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::Cell;
use ratatui::style::Style;
use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};

use super::lifecycle::*;
use super::*;
use crate::domain::fixtures::snapshot;
use crate::protocol::{PROTOCOL, ToEngine};
use crate::ui::forms::probe::Probe;
use crate::ui::inbox::channel;
use crate::ui::keymap::KeyMap;

fn key(code: KeyCode) -> Input {
    Input::Terminal(Event::Key(KeyEvent::from(code)), Timestamp::now())
}

fn type_command(inputs: &Sender, text: &str) {
    for c in text.chars() {
        inputs.send(key(KeyCode::Char(c))).expect("send");
    }
    inputs.send(key(KeyCode::Enter)).expect("send");
}

/// Everything on the screen, as one text.
fn screen(app: &App) -> String {
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("test terminal");
    let frame = terminal
        .draw(|frame| app.draw(frame, jiff::Timestamp::UNIX_EPOCH))
        .expect("draw");
    frame
        .buffer
        .content
        .iter()
        .map(ratatui::buffer::Cell::symbol)
        .collect()
}

/// Runs the loop until it ends. Returns its result, the effects and the frames.
/// `on_frame` gets the number of each frame and may send more.
fn run_with(on_frame: impl Fn(usize, &Sender)) -> (io::Result<()>, Vec<Effect>, Vec<String>) {
    let (sender, receiver) = channel();
    let mut app = App::new(KeyMap::default());
    let (mut effects, mut frames) = (Vec::new(), Vec::new());
    let result = event_loop(
        &mut app,
        &receiver,
        |app| {
            frames.push(screen(app));
            on_frame(frames.len(), &sender);
            Ok(())
        },
        |what| {
            let text = match what {
                What::Story(about) => &about.input.text,
                What::Post(about) => &about.input.text,
                What::Text(text) => text,
            };
            Ok(Edited::failed(format!("{text} and more")))
        },
        |effect| effects.push(effect),
    );
    (result, effects, frames)
}

#[test]
fn quitting_ends_the_loop_after_the_earlier_effects() {
    let (result, effects, _) = run_with(|_, inputs| {
        type_command(inputs, ":sync");
        type_command(inputs, ":q");
        type_command(inputs, ":sync");
    });

    assert!(result.is_ok());
    assert_eq!(effects, [Effect::Send(ToEngine::Sync)]);
}

#[test]
fn many_inputs_are_drawn_at_once() {
    let (_, _, frames) = run_with(|_, inputs| {
        inputs
            .send(Input::Terminal(Event::Resize(90, 30), Timestamp::now()))
            .expect("send");
        type_command(inputs, ":board");
        type_command(inputs, ":q");
    });

    assert_eq!(frames.len(), 1, "one frame before all the waiting inputs");
}

#[test]
fn every_kind_of_input_reaches_the_app() {
    let (result, _, frames) = run_with(|frame, inputs| match frame {
        1 => inputs.send(Input::Disconnected).expect("send"),
        2 => {
            let version = env!("CARGO_PKG_VERSION").into();
            let welcome = ToUi::Welcome {
                protocol: PROTOCOL,
                version,
                busy: 0,
            };
            inputs.send(Input::Message(welcome)).expect("send");
        }
        3 => {
            inputs.send(key(KeyCode::Char(':'))).expect("send");
            let paste = Event::Paste("quit".into());
            inputs
                .send(Input::Terminal(paste, Timestamp::now()))
                .expect("send");
        }
        _ => inputs.send(key(KeyCode::Enter)).expect("send"),
    });

    assert!(result.is_ok());
    assert!(frames[1].contains("The engine stopped."));
    assert!(!frames[2].contains("The engine stopped."));
    assert!(frames[3].contains(":quit"));
}

#[test]
fn without_input_it_draws_once_a_second() {
    let start = Instant::now();
    let (_, _, frames) = run_with(|frame, inputs| {
        if frame == 2 {
            type_command(inputs, ":q");
        }
    });

    assert_eq!(REDRAW, Duration::from_secs(1));
    assert!(start.elapsed() >= REDRAW);
    assert_eq!(frames.len(), 2);
}

#[test]
fn a_signal_ends_the_loop() {
    let (result, effects, _) = run_with(|_, inputs| {
        inputs.send(Input::Ended).expect("send");
    });

    assert!(result.is_ok());
    assert_eq!(effects, []);
}

#[test]
fn the_first_signal_asks_and_the_second_one_ends_at_once() {
    let (sender, receiver) = channel();
    let (end, ended) = mpsc::channel();
    let end = move |signal| end.send(signal).expect("send");
    listen_for_signals(sender, end).expect("listen");
    let limit = Duration::from_secs(10);

    signal_hook::low_level::raise(SIGTERM).expect("raise");
    let input = receiver.recv_timeout(limit);
    assert!(matches!(input, Ok(Input::Ended)), "{input:?}");
    assert!(ended.try_recv().is_err());

    signal_hook::low_level::raise(SIGINT).expect("raise");
    assert_eq!(ended.recv_timeout(limit), Ok(SIGINT));
}

#[test]
fn a_signal_ends_at_once_if_nobody_listens() {
    let (sender, receiver) = channel();
    drop(receiver);
    for signal in [SIGTERM, SIGHUP, SIGINT] {
        assert_eq!(ending([signal], &sender, false), [signal]);
    }
}

/// The signals that end the program at once.
fn ending(
    signals: impl IntoIterator<Item = i32>,
    sender: &Sender,
    ends_on_ctrl_c: bool,
) -> Vec<i32> {
    let ended = RefCell::new(Vec::new());
    let end = |signal| ended.borrow_mut().push(signal);
    on_signals(signals, sender, || ends_on_ctrl_c, end);
    ended.into_inner()
}

#[test]
fn a_closed_terminal_is_told_twice_and_still_only_asks() {
    let (sender, receiver) = channel();
    assert!(ending([SIGHUP, SIGHUP], &sender, false).is_empty());
    assert_eq!(receiver.try_iter().count(), 1, "it asks once");

    // The user has quit already.
    assert!(ending([SIGTERM, SIGHUP], &sender, true).is_empty());
    // Whoever asks again means it.
    assert_eq!(ending([SIGHUP, SIGTERM], &sender, false), [SIGTERM]);
}

#[test]
fn one_ctrl_c_ends_a_wait_that_the_user_knows_of() {
    let (sender, _receiver) = channel();
    assert!(ending([SIGINT], &sender, false).is_empty());
    assert_eq!(ending([SIGINT], &sender, true), [SIGINT]);
    assert!(ending([SIGTERM], &sender, true).is_empty());
}

#[test]
fn a_step_that_hangs_is_given_up() {
    let (_never, hangs) = mpsc::channel::<()>();
    let start = Instant::now();
    within(Duration::from_millis(50), move || {
        let _ = hangs.recv();
    });
    assert!(start.elapsed() >= Duration::from_millis(50));

    let (done, result) = mpsc::channel();
    within(Duration::from_secs(10), move || {
        done.send(()).expect("send");
    });
    assert!(result.try_recv().is_ok(), "it waits for the step");
}

#[test]
fn a_broken_terminal_ends_the_loop_with_its_error() {
    let (result, _, _) = run_with(|_, inputs| {
        let error = io::Error::other("the terminal is gone");
        inputs.send(Input::Broken(error)).expect("send");
    });
    assert_eq!(
        result.expect_err("an error").to_string(),
        "the terminal is gone"
    );
}

#[test]
fn a_failed_drawing_ends_the_loop() {
    let (_sender, receiver) = channel();
    let mut app = App::new(KeyMap::default());
    let result = event_loop(
        &mut app,
        &receiver,
        |_| Err(io::Error::other("no")),
        |_| Ok(Edited::default()),
        |_| {},
    );

    assert!(result.is_err());
}

fn written(write: impl Fn(&mut Vec<u8>) -> io::Result<()>) -> String {
    let mut out = Vec::new();
    write(&mut out).expect("write");
    String::from_utf8(out).expect("UTF-8")
}

/// Then the terminal selects text as it always does.
#[test]
fn without_the_mouse_the_terminal_keeps_it() {
    let entered = written(|out| enter(out, Modes::default()));
    assert!(entered.contains("?1049h"), "{entered:?}");
    for mode in ["?1000", "?1002", "?1003", "?1006"] {
        assert!(!entered.contains(mode), "{entered:?}");
    }
    // Moving alone is never asked for.
    let modes = Modes {
        mouse: true,
        exact_keys: false,
    };
    let entered = written(|out| enter(out, modes));
    assert!(!entered.contains("?1003"), "{entered:?}");
}

fn mouse(kind: MouseEventKind, (column, row): (u16, u16)) -> Input {
    let event = MouseEvent {
        kind,
        column,
        row,
        modifiers: KeyModifiers::NONE,
    };
    Input::Terminal(Event::Mouse(event), Timestamp::now())
}

/// Some terminals send them although nobody asked.
#[test]
fn moving_the_mouse_draws_nothing() {
    let start = Instant::now();
    let left = MouseButton::Left;
    let (_, _, frames) = run_with(|frame, inputs| {
        if frame == 1 {
            for kind in [
                MouseEventKind::Moved,
                MouseEventKind::Drag(left),
                MouseEventKind::Up(left),
            ] {
                inputs.send(mouse(kind, (3, 1))).expect("send");
            }
        } else {
            type_command(inputs, ":q");
        }
    });
    assert_eq!(frames.len(), 2);
    assert!(start.elapsed() >= REDRAW, "the second one is of the clock");
}

/// Otherwise the age of the data would stand still under a moving pointer.
#[test]
fn a_mouse_that_never_rests_does_not_stop_the_clock() {
    let (stop, stopped) = mpsc::channel::<()>();
    let stop = RefCell::new(Some(stop));
    let mover = RefCell::new(Some(stopped));
    let (_, _, frames) = run_with(|frame, inputs| {
        if let Some(stopped) = mover.borrow_mut().take() {
            let inputs = inputs.clone();
            thread::spawn(move || {
                let pause = Duration::from_millis(20);
                while stopped.recv_timeout(pause) == Err(RecvTimeoutError::Timeout) {
                    let _ = inputs.send(mouse(MouseEventKind::Moved, (3, 1)));
                }
            });
        }
        if frame == 2 {
            stop.take();
            type_command(inputs, ":q");
        }
    });
    assert_eq!(frames.len(), 2);
}

/// A click can wait behind the message that brings what it would hit.
#[test]
fn an_event_keeps_the_time_when_it_was_read() {
    for (early, shows_help) in [(1, false), (0, true)] {
        let mut app = App::new(KeyMap::default());
        // Drawn at the start of the epoch.
        screen(&app);
        let help = u16::try_from("   : Type a command   ".len()).expect("a column");
        let Input::Terminal(event, _) = mouse(MouseEventKind::Down(MouseButton::Left), (help, 2))
        else {
            panic!("a click")
        };
        let at = Timestamp::UNIX_EPOCH - jiff::SignedDuration::from_millis(early);
        handle(&mut app, Input::Terminal(event, at)).expect("no error");
        assert_eq!(screen(&app).contains("Open My work"), shows_help);
    }
}

#[test]
fn a_click_reaches_the_app() {
    let (_, _, frames) = run_with(|frame, inputs| match frame {
        1 => {
            let click = MouseEventKind::Down(MouseButton::Left);
            let help = "   : Type a command   ".len();
            let column = u16::try_from(help).expect("a column");
            inputs.send(mouse(click, (column, 2))).expect("send");
        }
        _ => type_command(inputs, ":q"),
    });
    assert!(frames[1].contains("Open My work"), "{}", frames[1]);
}

#[test]
fn leaving_undoes_what_entering_did() {
    let all = Modes {
        mouse: true,
        exact_keys: true,
    };
    let (entered, left) = (written(|out| enter(out, all)), written(leave));

    // The other screen, pasting in one piece, clicks, drags and their form, and
    // the focus.
    for mode in ["?1049", "?2004", "?1000", "?1002", "?1006", "?1004"] {
        assert!(entered.contains(&format!("{mode}h")), "{entered:?}");
        assert!(left.contains(&format!("{mode}l")), "{left:?}");
    }
    // Each screen has its own keys, so they go first.
    assert!(entered.find("?1049h") < entered.find("\x1b[>7u"));
    let keys = left.find("\x1b[<1u").expect("the keys are as before");
    assert!(keys < left.find("?1049l").expect("the other screen goes"));
    assert!(
        left.contains("\x1b[0 q"),
        "the shape of the cursor: {left:?}"
    );
    assert!(left.ends_with("?25h"), "the cursor is back: {left:?}");
}

#[test]
fn a_panic_is_reported_without_its_message() {
    let (end, ended) = mpsc::channel();
    let (end, me) = (Mutex::new(end), thread::current().id());
    let original = panic::take_hook();

    on_panic(move |text| {
        // Tests in other threads may panic as well.
        if thread::current().id() == me {
            end.lock().expect("lock").send(text).expect("send");
        }
    });
    let result = panic::catch_unwind(|| panic!("made up"));
    panic::set_hook(original);

    assert!(result.is_err());
    let text = ended.try_recv().expect("a text");
    assert!(
        text.starts_with("cruisectl crashed at src/ui/terminal/tests.rs:"),
        "{text}"
    );
    assert!(text.ends_with("Please report it: https://github.com/simobrusch/cruisectl/issues"));
    assert!(!text.contains("made up"), "{text}");
}

#[test]
fn no_color_turns_colors_off() {
    let plain = |value: Option<&str>| theme(value.map(OsStr::new)).good() == Style::new();

    assert!(plain(Some("1")));
    assert!(!plain(None));
    assert!(!plain(Some("")), "an empty value counts as not set");
}

/// Terminals disagree about the width of some emojis, so half of one can stay
/// where the app believes that nothing is.
#[test]
fn a_new_screen_leaves_nothing_of_the_last_one() {
    let mut app = App::new(KeyMap::default());
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("test terminal");
    let mut drawn = None;
    let leftover = Cell::new("\u{1f1e8}");
    let has_leftover = |terminal: &Terminal<TestBackend>| {
        let buffer = terminal.backend().buffer();
        buffer.content.contains(&leftover)
    };
    let enter = KeyCode::Enter;
    for (keys, is_new) in [
        (&[][..], false),
        (&[KeyCode::Char(':'), KeyCode::Esc], false),
        (&[KeyCode::Char('?')], true),
        (
            &[
                KeyCode::Char(':'),
                KeyCode::Char('l'),
                KeyCode::Char('o'),
                KeyCode::Char('g'),
                enter,
            ],
            true,
        ),
        (&[], false),
    ] {
        draw(&mut terminal, &app, &mut drawn).expect("draw");
        let place = std::iter::once((70, 20, &leftover));
        terminal.backend_mut().draw(place).expect("draw");
        for code in keys {
            app.on_key(KeyEvent::from(*code), jiff::Timestamp::UNIX_EPOCH);
        }
        draw(&mut terminal, &app, &mut drawn).expect("draw");
        assert_eq!(has_leftover(&terminal), !is_new, "{keys:?}");
    }

    app.on_key(
        KeyEvent::new(KeyCode::Char('l'), KeyModifiers::CONTROL),
        jiff::Timestamp::UNIX_EPOCH,
    );
    draw(&mut terminal, &app, &mut drawn).expect("draw");
    assert!(!has_leftover(&terminal), "Ctrl+l draws everything anew");
}

/// What was typed there was for the editor, and the next keys are for us again.
#[test]
fn the_terminal_comes_back_after_the_editor() {
    let (sender, receiver) = channel();
    let mut app = App::new(KeyMap::default());
    app.on_message(ToUi::Snapshot(Box::new(snapshot())));
    app.show_form(Box::new(Probe::default()), None);
    let before = app.scene();
    let mut frames = Vec::new();
    let result = event_loop(
        &mut app,
        &receiver,
        |app| {
            frames.push(screen(app));
            match frames.len() {
                1 => sender.send(key(KeyCode::Tab)).expect("send"),
                2 => sender.send(key(KeyCode::Char('!'))).expect("send"),
                _ => sender.send(Input::Ended).expect("send"),
            }
            Ok(())
        },
        |what| {
            let What::Text(text) = what else {
                panic!("{what:?}");
            };
            sender.send(key(KeyCode::Char('x'))).expect("send");
            Ok(Edited {
                text: Some(format!("{text}Hello")),
                ..Edited::default()
            })
        },
        |_| {},
    );

    assert!(result.is_ok());
    assert!(frames[1].contains("text=<Hello>"), "{}", frames[1]);
    assert!(frames[2].contains("text=<Hello!>"), "{}", frames[2]);
    // Whatever the editor left there is drawn over.
    assert_ne!(app.scene(), before);
}
