//! Runs the real program: its commands, and its UI in a pseudo-terminal.

#[path = "binary/closing.rs"]
mod closing;
#[path = "binary/comments.rs"]
mod comments;
#[path = "binary/crash.rs"]
mod crash;
#[path = "binary/demo.rs"]
mod demo;
#[path = "binary/editor.rs"]
mod editor;
#[path = "binary/home.rs"]
mod home;
#[path = "binary/late_answers.rs"]
mod late_answers;
#[path = "binary/no_network.rs"]
mod no_network;
#[path = "binary/restart.rs"]
mod restart;
#[path = "binary/settings.rs"]
mod settings;
#[path = "binary/terminals.rs"]
mod terminals;
#[path = "binary/two_windows.rs"]
mod two_windows;
#[path = "binary/ui.rs"]
mod ui;
#[path = "binary/way_out.rs"]
mod way_out;

use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};

use home::Home;
use rustix::process::Signal;
use tempfile::TempDir;

/// Otherwise the shell would go on without showing what is typed.
#[test]
fn a_signal_while_a_token_is_typed_gives_the_terminal_back() {
    let home = Home::new();
    for signal in [Signal::INT, Signal::TERM, Signal::HUP] {
        let mut ui = home.open(&["login", "github"]);
        ui.wait_for(&["GitHub API token"]);
        ui.wait_until_hidden();

        ui.signal(signal);

        assert_ne!(ui.ended(), 0, "{signal:?}");
        ui.assert_normal_terminal();
    }
}

/// Runs the program with an empty home, so no real settings are read or written.
/// Never run `login` or `logout` here: they reach the real keyring.
fn run_in(home: &Path, args: &[&str], input: &str) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_cruisectl"))
        .args(args)
        .env("HOME", home)
        .env_remove("XDG_CONFIG_HOME")
        .env_remove("XDG_DATA_HOME")
        .env_remove("XDG_RUNTIME_DIR")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the cruisectl binary should start");
    let mut stdin = child.stdin.take().expect("piped");
    // The program may exit without reading, which closes the pipe.
    let _ = stdin.write_all(input.as_bytes());
    drop(stdin);
    child.wait_with_output().expect("should finish")
}

const NEEDS_TERMINAL: &str = "cruisectl needs a terminal, so run it without a pipe or redirect.\n";

fn cruisectl(args: &[&str]) -> Output {
    let home = TempDir::new().expect("temp dir");
    run_in(home.path(), args, "")
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

#[test]
fn version_is_printed() {
    let output = cruisectl(&["--version"]);

    assert_eq!(output.status.code(), Some(0));
    assert_eq!(text(&output.stdout), "cruisectl 0.1.0\n");
}

#[test]
fn help_hides_engine() {
    let output = cruisectl(&["--help"]);
    let help = text(&output.stdout);

    assert_eq!(output.status.code(), Some(0));
    assert!(help.contains("--demo"), "{help}");
    assert!(help.contains("--profile"), "{help}");
    assert!(!help.contains("engine"), "{help}");
}

#[test]
fn demo_and_profile_conflict() {
    let output = cruisectl(&["--demo", "--profile", "work"]);

    assert_eq!(output.status.code(), Some(2));
}

#[test]
fn stop_says_when_nothing_runs() {
    let all: [&[&str]; 3] = [
        &["stop"],
        &["stop", "--demo"],
        &["stop", "--profile", "work"],
    ];

    for args in all {
        let output = cruisectl(args);

        assert_eq!(output.status.code(), Some(0), "{args:?}");
        assert_eq!(text(&output.stdout), "The engine isn't running.\n");
    }
}

#[test]
fn demo_and_profile_conflict_across_a_command() {
    let all: [&[&str]; 2] = [
        &["--demo", "stop", "--profile", "work"],
        &["--profile", "work", "stop", "--demo"],
    ];

    for args in all {
        let output = cruisectl(args);

        assert_eq!(output.status.code(), Some(2), "{args:?}");
    }
}

#[test]
fn a_first_start_without_a_terminal_does_not_wait() {
    let output = cruisectl(&["--profile", "work"]);

    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        text(&output.stderr),
        "No settings yet. In a terminal, run: cruisectl setup --profile work\n"
    );
}

#[test]
fn setup_without_a_terminal_names_what_is_missing() {
    let home = TempDir::new().expect("temp dir");

    let setup = run_in(
        home.path(),
        &["setup"],
        "a.atlassian.net\na@example.com\n~\n",
    );

    assert_eq!(setup.status.code(), Some(1));
    assert_eq!(text(&setup.stdout), "");
    assert_eq!(
        text(&setup.stderr),
        "Setup has to ask for your Jira site, email, token and board. \
         In a terminal, run: cruisectl setup\n"
    );
}

#[test]
fn a_bad_profile_name_is_refused() {
    let output = cruisectl(&["--profile", "../x"]);

    assert_eq!(output.status.code(), Some(1));
    assert!(text(&output.stderr).contains("not a valid profile name"));
}
