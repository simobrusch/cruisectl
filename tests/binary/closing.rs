//! What happens after the UI has closed, while the program still has work to do.
//!
//! The real program only waits then if the disk is slow. So the tests here run this
//! test program itself in a terminal, with the ignored test below.

use std::io::stdin;
use std::time::Duration;
use std::{fs, thread};

use cruisectl::ui::inbox::channel;
use cruisectl::ui::terminal;
use rustix::process::Signal;

use super::crash::{file, home_of_this_program, open_test, run_ui};
use super::home::{Home, until};
use super::ui::Ui;

/// After the UI, it works for a second, waits with the knowledge of the user, and
/// reads a line as the shell does.
#[test]
#[ignore = "needs a terminal and ends the process"]
fn ui_with_work_after_it() {
    let (sender, inputs) = channel();
    let _ = run_ui(sender, &inputs, |_| {});
    thread::sleep(Duration::from_secs(1));
    fs::write(file("worked"), "").expect("write");
    terminal::end_on_ctrl_c();
    println!("Saving...");
    fs::write(file("waits"), "").expect("write");
    // Enough for a thread that still reads the keys, which nobody else does now.
    thread::sleep(Duration::from_millis(500));
    let mut line = String::new();
    stdin().read_line(&mut line).expect("read");
    println!("The shell got {}.", line.trim());
}

fn open(home: &Home) -> Ui {
    open_test(home, "closing::ui_with_work_after_it")
}

fn has(home: &Home, name: &str) -> bool {
    home.path().join(name).exists()
}

#[test]
fn what_is_typed_after_the_ui_is_for_the_shell() {
    let home = home_of_this_program();
    let mut ui = open(&home);
    ui.command(":q");
    ui.wait_for(&["Saving..."]);

    ui.press("ls\r");

    ui.wait_for(&["The shell got ls."]);
    assert_eq!(ui.ended(), 0);
}

#[test]
fn a_ctrl_c_ends_the_wait_after_the_ui() {
    let home = home_of_this_program();
    let mut ui = open(&home);
    ui.command(":q");
    until("it waits", || has(&home, "waits"));

    ui.press("\x03");

    assert_ne!(ui.ended(), 0);
    ui.assert_normal_terminal();
}

/// The system tells of it, and so does the shell.
#[test]
fn a_closed_window_does_not_end_the_work_after_the_ui() {
    let home = home_of_this_program();
    let mut ui = open(&home);

    ui.close_window();
    ui.signal(Signal::HUP);

    until("the work is done", || has(&home, "worked"));
}
