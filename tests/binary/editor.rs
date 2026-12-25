//! The user's editor in the terminal of cruisectl, and the terminal after it.

use std::fs;
use std::os::unix::fs::PermissionsExt;

use super::home::{Home, until};
use super::ui::Ui;

/// The demo with a script as the editor.
fn start(home: &Home, script: &str) -> Ui {
    let editor = home.path().join("my editor");
    fs::write(&editor, format!("#!/bin/sh\n{script}\n")).expect("write");
    fs::set_permissions(&editor, fs::Permissions::from_mode(0o755)).expect("a program");
    let mut env = home.env();
    env.push(("VISUAL", format!("'{}' --flag", editor.display())));
    env.push(("PATH", "/usr/bin:/bin".into()));
    let program = std::path::Path::new(env!("CARGO_BIN_EXE_cruisectl"));
    let ui = Ui::start(program, &["--demo"], &env, 80, 24);
    ui.wait_for(&["DEMO", "PAY-155"]);
    ui
}

/// The same with a form for a new story.
fn form(home: &Home, script: &str) -> Ui {
    let mut ui = start(home, script);
    ui.press("w");
    ui.wait_for(&["Ctrl+s Create"]);
    ui.press("Pay by card\t");
    ui.wait_for(&["Pay by card", "Enter Write"]);
    ui
}

#[test]
fn the_editor_gets_the_keys_and_its_text_comes_back() {
    let home = Home::new();
    let mut ui = form(
        &home,
        r#"echo "Ready $1"; read -r line; echo "Typed $line" > "$2""#,
    );

    ui.press("\r");
    ui.wait_for(&["Ready --flag"]);
    let has_exact_keys = |ui: &Ui| {
        let written = ui.written();
        written.rfind("\x1b[>7u") > written.rfind("\x1b[<1u")
    };
    assert!(!has_exact_keys(&ui), "the editor has its own keys");
    ui.press("some words\r");

    ui.wait_for(&["Typed some words", "Pay by card", "Ctrl+s Create"]);
    assert!(ui.has_mouse() && has_exact_keys(&ui));
    ui.press("\x13");
    ui.wait_for(&["Created PAY-"]);
    ui.quit();
}

/// It leaves the terminal in a state that nobody can use.
#[test]
fn an_editor_that_crashes_leaves_a_clean_terminal_and_the_text() {
    let home = Home::new();
    let script = r#"stty raw -echo; printf '\033[?1049h\033[?25lBroken'; echo Half > "$2"; sleep 0.2; kill -9 $$"#;
    let mut ui = form(&home, script);

    ui.press("\r");
    ui.wait_for(&["ended with an error", "Use what it saved?"]);

    ui.answer("y");
    ui.wait_for(&["Half", "Pay by card", "Ctrl+s Create"]);
    ui.press("\x1b");
    ui.wait_for(&["Kept as a draft."]);
    ui.quit();
}

/// The editor saved it, but cruisectl was gone before it could take it.
#[test]
fn a_text_whose_window_was_closed_is_offered_again() {
    let home = Home::new();
    let script = r#"echo "Half a story" > "$2"; echo Saved; sleep 30"#;
    let mut ui = form(&home, script);
    ui.press("\r");
    ui.wait_for(&["Saved"]);
    drop(ui);

    let mut ui = start(&home, script);
    ui.command(":backlog");
    ui.wait_for(&["Backlog", "pts"]);
    // The draft comes to the list only once it is saved.
    until("the draft is the last one", || {
        ui.press("G");
        ui.shows("Pay by card")
    });
    ui.press("\r");
    ui.wait_for(&["still in your editor"]);
    ui.answer("y");
    ui.wait_for(&["Half a story", "Ctrl+s Create"]);
    ui.press("\x1b");
    ui.wait_for(&["Kept as a draft."]);

    // Now it is safe, so the file is gone.
    let folder = home.path().join(".local/share/cruisectl/demo/editing");
    until("the file goes", || {
        fs::read_dir(&folder).expect("the folder").next().is_none()
    });
    ui.quit();
}

/// The form of a comment on a story of the board.
fn comment(ui: &mut Ui) {
    ui.press("/");
    ui.wait_for(&["/"]);
    ui.press("PAY-142\r");
    ui.wait_for(&["1 of "]);
    ui.press("c");
    ui.wait_for(&["Comment on PAY-142", "Ctrl+e"]);
}

/// Nothing was typed in cruisectl itself, and its engine goes on.
#[test]
fn a_comment_that_was_only_in_the_editor_is_offered_again() {
    let home = Home::new();
    let script = r#"echo "Half a comment" > "$2"; echo Saved; sleep 30"#;
    let mut ui = start(&home, script);
    comment(&mut ui);
    ui.press("\x05");
    ui.wait_for(&["Saved"]);
    drop(ui);

    let mut ui = start(&home, script);
    comment(&mut ui);

    ui.wait_for(&["Half a comment"]);
    ui.press("\x1b");
    ui.wait_for(&["Kept as a draft"]);
    ui.quit();
}

/// Ctrl+C in an editor that leaves it to the terminal ends that, not us.
#[test]
fn ctrl_c_ends_only_the_editor() {
    let home = Home::new();
    let mut ui = form(&home, "echo Ready; sleep 30");
    ui.press("\r");
    ui.wait_for(&["Ready"]);

    ui.press("\x03");

    ui.wait_for(&["ended with an error", "Pay by card"]);
    ui.press("\x1b");
    ui.wait_for(&["Kept as a draft."]);
    ui.quit();
}
