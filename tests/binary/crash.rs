//! A panic in any thread gives the terminal back and ends the program.
//!
//! The real program does not panic on request. So the tests here run this test
//! program itself in a terminal, with one of the ignored tests below.

use std::io::stdout;
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::Duration;
use std::{env, fs, io, thread};

use cruisectl::paths::{Paths, Profile};
use cruisectl::ui::app::{App, Effect};
use cruisectl::ui::editor::Editor;
use cruisectl::ui::inbox::{Receiver, Sender, channel};
use cruisectl::ui::keymap::KeyMap;
use cruisectl::ui::terminal::{self, Input};

use super::home::{Home, until};
use super::ui::Ui;

/// The home folder of the test, where files tell each side what to do.
pub fn file(name: &str) -> PathBuf {
    PathBuf::from(env::var_os("HOME").expect("a home")).join(name)
}

pub fn run_ui(sender: Sender, inputs: &Receiver, on_effect: impl FnMut(Effect)) -> io::Result<()> {
    terminal::end_on_panic();
    let paths = Paths::for_profile(&Profile::demo()).expect("paths");
    let editor = Editor::of_user(&paths, |_| None);
    terminal::run(
        App::new(KeyMap::default()),
        sender,
        inputs,
        &editor,
        on_effect,
    )
}

/// `:sync` starts a thread that panics once the file `panic` is there.
#[test]
#[ignore = "needs a terminal and ends the process"]
fn ui_with_a_panic_in_the_background() {
    let (sender, inputs) = channel();
    let _ = run_ui(sender, &inputs, |_| {
        thread::spawn(|| {
            fs::write(file("ready"), "").expect("write");
            until("the test wants a panic", || file("panic").exists());
            panic!("made up");
        });
    });
}

/// `:sync` starts a thread that panics, and closes the UI at the same time.
/// Both want to write, and cannot until each has begun.
#[test]
#[ignore = "needs a terminal and ends the process"]
fn ui_with_a_panic_while_it_closes() {
    /// Enough for a thread to get stuck. The limit of this test: the program
    /// gives a crash report 500 ms and then ends without it, so the test fails
    /// if two of these moments take longer than that. Nothing outside the
    /// program shows that a thread waits for a lock, so it has to guess.
    const MOMENT: Duration = Duration::from_millis(50);
    let (sender, inputs) = channel();
    let quit = sender.clone();
    let _ = run_ui(sender, &inputs, |_| {
        let (quit, (asked, was_asked)) = (quit.clone(), mpsc::channel());
        thread::spawn(move || {
            let output = stdout().lock();
            thread::spawn(|| panic!("made up"));
            thread::sleep(MOMENT);
            quit.send(Input::Ended).expect("send");
            asked.send(()).expect("send");
            thread::sleep(MOMENT);
            drop(output);
        });
        // Otherwise the UI would draw first.
        was_asked.recv().expect("receive");
    });
    // The panic ends the program.
    loop {
        thread::park();
    }
}

/// Opens this test program with one of the tests above.
fn open(home: &Home, test: &str) -> Ui {
    open_test(home, &format!("crash::{test}"))
}

pub fn open_test(home: &Home, name: &str) -> Ui {
    let ui = home.open(&["--ignored", "--exact", name, "--nocapture"]);
    ui.wait_for(&["Loading..."]);
    ui
}

pub fn home_of_this_program() -> Home {
    Home::new().with_program(env::current_exe().expect("this program"))
}

fn assert_crash_report(ui: &Ui) {
    ui.assert_normal_terminal();
    ui.wait_for(&[
        "cruisectl crashed at tests/binary/crash.rs",
        "Please report it",
    ]);
    assert!(!ui.shows("Loading..."), "{}", ui.text());
    assert!(!ui.shows("made up"), "{}", ui.text());
}

#[test]
fn a_panic_in_the_background_ends_the_program() {
    let home = home_of_this_program();
    let mut ui = open(&home, "ui_with_a_panic_in_the_background");
    fs::write(home.path().join("panic"), "").expect("write");

    ui.command(":sync");

    assert_eq!(ui.ended(), 1);
    assert_crash_report(&ui);
}

#[test]
fn the_mouse_is_off_after_a_crash() {
    let home = home_of_this_program();
    let mut ui = open(&home, "ui_with_a_panic_in_the_background");
    until("the mouse is on", || ui.has_mouse());
    fs::write(home.path().join("panic"), "").expect("write");

    ui.command(":sync");

    assert_eq!(ui.ended(), 1);
    until("the mouse is off", || !ui.has_mouse());
}

#[test]
fn a_panic_with_paused_output_still_gives_the_keys_back() {
    let home = home_of_this_program();
    let mut ui = open(&home, "ui_with_a_panic_in_the_background");
    ui.command(":sync");
    until("the thread runs", || home.path().join("ready").exists());

    ui.pause_output();
    // The UI wants to draw this and gets stuck. If it is too slow for that, the
    // test still passes, but proves less.
    ui.press(":");
    thread::sleep(Duration::from_millis(300));
    fs::write(home.path().join("panic"), "").expect("write");

    assert_eq!(ui.ended(), 1);
    ui.assert_normal_keys();
}

#[test]
fn a_panic_while_the_ui_closes_is_still_reported() {
    let home = home_of_this_program();
    let mut ui = open(&home, "ui_with_a_panic_while_it_closes");

    ui.command(":sync");

    assert_eq!(ui.ended(), 1);
    assert_crash_report(&ui);
}
