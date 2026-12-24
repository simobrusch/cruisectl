//! Terminals inside the real program, in a real terminal.

use rustix::process::Signal;

use super::home::{Home, until};
use super::ui::Ui;

const WAY_OUT: &str = "\x11";

/// A shell of the demo in the home folder of the test, which is empty.
fn shell(home: &Home) -> Ui {
    let mut ui = home.open(&["--demo"]);
    ui.wait_for(&["DEMO", "PAY-155"]);
    ui.command(":shell");
    ui.wait_for(&["TYPING"]);
    // Only the answer of the shell has this text, not what is typed.
    ui.press("echo rea''dy\r");
    ui.wait_for(&["ready"]);
    ui
}

fn leave(ui: &mut Ui) {
    ui.press(WAY_OUT);
    ui.wait_for(&["NAVIGATION"]);
}

#[test]
fn a_shell_keeps_running_after_the_ui_is_closed() {
    let home = Home::new();
    let mut ui = shell(&home);
    ui.press("kept='still here'\r");
    leave(&mut ui);
    ui.quit();

    let mut ui = home.open(&["--demo"]);
    ui.wait_for(&["DEMO", "PAY-155"]);
    // It is in its pane again.
    ui.command(":agents");
    ui.wait_for(&["NAVIGATION", "ready"]);
    ui.press("i");
    ui.wait_for(&["TYPING"]);
    ui.press("echo \"it is $kept\"\r");
    ui.wait_for(&["it is still here"]);
    leave(&mut ui);
    ui.quit();
}

/// The modes go on, and everything is off again however the UI ends.
#[test]
fn the_terminal_is_as_before_after_each_end() {
    let home = Home::new();
    let mut ui = shell(&home);
    assert!(ui.written().contains("\x1b[>7u"), "exact keys are on");
    ui.press("printf '\\033[6 q\\033[?1003h\\033[>1u'\r");
    until("the bar of the program", || {
        ui.written().contains("\x1b[6 q")
    });
    leave(&mut ui);
    ui.quit();

    for signal in [Signal::TERM, Signal::HUP] {
        let mut ui = shell(&home);
        ui.signal(signal);
        ui.ended();
        ui.assert_normal_terminal();
    }
}

/// As terminals with Kitty's protocol send it.
#[test]
fn exact_keys_reach_the_program_and_lead_out() {
    let home = Home::new();
    let mut ui = shell(&home);
    ui.press("cat -v\r");
    // Ctrl+a, its end, and Alt+x.
    ui.press("\x1b[97;5u\x1b[97;5:3u\x1b[120;3u\r");
    ui.wait_for(&["^A^[x"]);
    ui.press("\x1b[99;5u");
    ui.press("\x1b[113;5u\x1b[113;5:3u");
    ui.wait_for(&["NAVIGATION"]);
    ui.quit();
}

/// Nothing that a program writes gets through to the terminal around us.
#[test]
fn a_program_cannot_reach_the_terminal_around_it() {
    let home = Home::new();
    let mut ui = shell(&home);
    ui.press(
        "printf '\\033]52;c;aGk=\\007\\033]0;tit''le\\007\\033[?1003h\\033]52;c;?\\007do''ne'\r",
    );
    ui.wait_for(&["done", "Something needs your answer."]);
    let written = ui.written();
    for sequence in ["\x1b]52", "\x1b]0;", "\x1b[?1003h"] {
        assert!(!written.contains(sequence), "{sequence:?}");
    }
    leave(&mut ui);
    ui.wait_for(&["clipboard"]);
    ui.answer("y");
    until("the clipboard is set", || {
        ui.written().contains("\x1b]52;c;aGk=\x1b\\")
    });
    ui.quit();
}

#[test]
fn a_big_paste_arrives_whole_and_in_order() {
    let home = Home::new();
    let mut ui = shell(&home);
    ui.press(
        "stty -echo; echo go''es on; cat > pasted; stty echo; wc -l < pasted; echo fin''ished\r",
    );
    // The prompt would take a paste without a question.
    ui.wait_for(&["goes on"]);
    let lines: String = (0..3_000).map(|n| format!("line {n}\n")).collect();
    ui.press(&format!("\x1b[200~{lines}\x1b[201~"));
    ui.wait_for(&["Paste 3000 lines?"]);
    ui.answer("y");
    ui.wait_for(&["TYPING"]);
    ui.press("\x04");
    ui.wait_for(&["finished"]);

    let pasted = std::fs::read_to_string(home.path().join("pasted")).expect("the file");
    assert!(pasted == lines, "{} of {}", pasted.len(), lines.len());
    leave(&mut ui);
    ui.quit();
}

/// More than the 1024 bytes that are read in one go. The rest must not wait for
/// another key.
#[test]
fn what_comes_at_once_is_read_at_once() {
    let home = Home::new();
    let mut ui = shell(&home);
    ui.press("stty -echo; echo go''es on; cat > typed\r");
    ui.wait_for(&["goes on"]);
    // As from a terminal that doesn't mark a paste.
    ui.press(&"some keys\r".repeat(400));
    let typed = home.path().join("typed");
    until("all lines", || {
        std::fs::read_to_string(&typed).is_ok_and(|text| text == "some keys\n".repeat(400))
    });

    let lines = "a line\n".repeat(300);
    ui.press(&format!("key\x1b[200~{lines}\x1b[201~"));
    ui.wait_for(&["Paste 300 lines?"]);
    ui.answer("n");
    ui.wait_for(&["TYPING"]);
    ui.press("\x03");
    leave(&mut ui);
    ui.quit();
}

/// Nobody could get the keys, so nothing may look as if somebody did.
#[test]
fn a_shell_that_died_with_its_engine_takes_no_keys() {
    let home = Home::new();
    let mut ui = shell(&home);
    home.kill_engine();
    ui.wait_for(&["The engine stopped."]);
    ui.press(WAY_OUT);
    ui.wait_until("navigation", |screen| !screen.contains("TYPING"));
    ui.press("r");
    ui.wait_until("connection", |screen| {
        !screen.contains("The engine stopped.") && screen.contains("shell")
    });

    ui.wait_until("the end of the shell", |screen| {
        !screen.contains("NAVIGATION") && !screen.contains("TYPING")
    });
    // If the new engine tells first which sessions there are, the list is back
    // instead of the last text, and the key would be for another program.
    if ui.shows("ENDED") {
        ui.press("i");
    }
    ui.command(":board");
    ui.wait_for(&["To Do", "In Progress"]);
    ui.quit();
}

#[test]
fn the_key_in_the_settings_leads_out() {
    let home = Home::new();
    let account = "[jira]\nsite = \"a.atlassian.net\"\nemail = \"a@example.com\"\nboard = 7\n";
    home.write_settings("default", &format!("leave_terminal = \"f12\"\n{account}"));
    let mut ui = home.open(&[]);
    ui.wait_for(&["No connection to Jira yet."]);
    ui.command(":shell");
    ui.wait_for(&["TYPING", "F12 Stop typing"]);

    // The usual key is for the program now. Else the terminal itself takes it.
    ui.press("stty -ixon; echo rea''dy; cat -v\r");
    ui.wait_for(&["ready"]);
    ui.press(WAY_OUT);
    ui.press("\r");
    ui.wait_for(&["^Q", "TYPING"]);
    ui.press("\x1b[24~");
    ui.wait_for(&["NAVIGATION"]);
    ui.quit();
}

/// Two shells side by side in a large window.
fn two_shells(home: &Home) -> Ui {
    let mut ui = home.open_sized(&["--demo"], 160, 45);
    ui.wait_for(&["DEMO", "PAY-155"]);
    ui.command(":shell");
    ui.wait_for(&["TYPING"]);
    ui.press("echo le''ft\r");
    ui.wait_for(&["left"]);
    leave(&mut ui);
    ui.press("\x17v\x17L");
    ui.command(":shell");
    ui.wait_for(&["TYPING"]);
    ui.press("echo rig''ht\r");
    ui.wait_for(&["left", "right"]);
    leave(&mut ui);
    ui
}

fn kept_panes(home: &Home) -> std::path::PathBuf {
    let profile = cruisectl::paths::Profile::demo();
    home.paths(&profile).data_dir.join("panes.json")
}

#[test]
fn panes_are_there_again_after_a_restart() {
    let home = Home::new();
    two_shells(&home).quit();

    let mut ui = home.open_sized(&["--demo"], 160, 45);
    ui.wait_for(&["DEMO", "PAY-155"]);
    ui.command(":agents");
    ui.wait_for(&["left", "right", "NAVIGATION", "│"]);
    ui.quit();
}

/// Neither a damaged file nor sessions that are gone may keep anyone out.
#[test]
fn a_broken_arrangement_does_not_prevent_the_start() {
    let home = Home::new();
    two_shells(&home).quit();
    home.kill_engine();
    let mut ui = home.open_sized(&["--demo"], 160, 45);
    ui.wait_for(&["DEMO", "PAY-155"]);
    ui.command(":agents");
    ui.wait_for(&["Sessions"]);
    ui.quit();

    std::fs::write(kept_panes(&home), "{\"version\":1,").expect("write");
    let mut ui = home.open(&["--demo"]);
    ui.wait_for(&["are damaged"]);
    ui.command(":agents");
    ui.wait_for(&["Running"]);
    ui.quit();
}
