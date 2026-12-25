//! Starting with settings, but without a connection to anything.

use super::NEEDS_TERMINAL;
use super::home::Home;

const JIRA: &str = "[jira]\nsite = \"a.atlassian.net\"\nemail = \"a@example.com\"\nboard = 7\n";
const NO_JIRA: &str = "No connection to Jira yet. ";

#[test]
fn without_a_token_the_screens_say_what_to_do() {
    let home = Home::new();
    home.write_settings("default", JIRA);
    let mut ui = home.open(&[]);

    ui.wait_for(&[NO_JIRA]);
    for command in [":board", ":backlog"] {
        ui.command(command);
        ui.wait_until("open prompt", |screen| !screen.contains(command));
        ui.wait_for(&[NO_JIRA]);
    }
    ui.command(":pipelines");
    ui.wait_for(&["No connection to GitHub yet. Add a repo that is on GitHub to your settings."]);
    assert!(!ui.shows("DEMO"));
    ui.quit();
}

/// It may be on a disk that is not plugged in.
#[test]
fn a_missing_repo_folder_is_shown_but_does_not_stop_the_start() {
    let home = Home::new();
    home.write_settings("default", &format!("{JIRA}[[repos]]\npath = \"~/usb\"\n"));
    let mut ui = home.open(&[]);
    ui.wait_for(&[
        NO_JIRA,
        "The repo folder \"~/usb\" is missing, so it is left out.",
    ]);

    ui.press("j");

    // It stays, also behind the problems of the engine.
    ui.wait_for(&["The repo folder \"~/usb\" is missing, so it is left out."]);
    ui.command(":agents");
    ui.wait_for(&[
        "No connection to Jira yet. Could not reach your keyring.",
        "(2 more)",
    ]);
    ui.quit();
}

#[test]
fn a_profile_has_its_own_settings_and_engine() {
    let home = Home::new();
    home.write_settings("work", &format!("{JIRA}[keys]\nhelp = [\"z\"]\n"));
    let mut ui = home.open(&["--profile", "work"]);
    ui.wait_for(&[NO_JIRA, "z All keys"]);

    ui.press("z");

    ui.wait_for(&["Open My work"]);
    assert!(home.engine_command().contains("--profile work"));
    ui.quit();
}

#[test]
fn mistakes_in_the_settings_name_the_file_and_the_line() {
    let home = Home::new();
    let one = home.write_settings("default", &format!("{JIRA}zzz = 1\n"));
    let file = one.display();

    let output = home.run(&[]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        format!("There is a mistake in {file}, line 5: \"zzz\" is not a setting. Remove it.\n")
    );

    let keys = "[keys]\ncomment = [\"j\"]\nundoo = [\"z\"]\n";
    home.write_settings("default", &format!("{JIRA}{keys}"));
    let output = home.run(&[]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        format!(
            "There are 2 mistakes in {file}:\n\
             line 6: \"j\" is used for both move_down and comment.\n\
             line 7: \"undoo\" isn't an action. Did you mean \"undo\"?\n"
        )
    );
    assert!(home.engines().is_empty());
}

#[test]
fn a_mistake_in_a_key_is_on_the_line_of_its_action() {
    let home = Home::new();
    let keys = "[keys]\nhelp = [\"z\"]\nundo = [\"help\"]\n";
    let file = home.write_settings("default", &format!("{JIRA}{keys}"));

    let output = home.run(&[]);

    let error = String::from_utf8_lossy(&output.stderr);
    let start = format!("There is a mistake in {}, line 7: undo: ", file.display());
    assert!(error.starts_with(&start), "{error}");
}

#[test]
fn errors_cannot_control_the_terminal() {
    let home = Home::new();
    let file = home.write_settings("default", "\"\\u001b]0;owned\\u0007\" = 1\nb = 1\n");

    let output = home.run(&[]);

    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        format!(
            "There are 2 mistakes in {}:\n\
             line 1: \"]0;owned\" is not a setting. Remove it.\n\
             line 2: \"b\" is not a setting. Remove it.\n",
            file.display()
        )
    );
}

#[test]
fn settings_that_cannot_be_read_are_named() {
    let home = Home::new();
    let file = home.write_settings("default", "");
    std::fs::remove_file(&file).expect("remove");
    std::fs::create_dir(&file).expect("create");

    let output = home.run(&[]);

    assert_eq!(output.status.code(), Some(1));
    let error = String::from_utf8_lossy(&output.stderr);
    assert_eq!(
        error,
        format!("Could not read {}: is a directory.\n", file.display())
    );
}

#[test]
fn without_a_terminal_nothing_starts() {
    let home = Home::new();
    home.write_settings("default", JIRA);

    for args in [&["--demo"][..], &[]] {
        let output = home.run(args);

        assert_eq!(output.status.code(), Some(1), "{args:?}");
        assert_eq!(String::from_utf8_lossy(&output.stderr), NEEDS_TERMINAL);
        assert!(output.stdout.is_empty());
        assert!(home.engines().is_empty(), "{args:?}");
    }
}

#[test]
fn the_mouse_can_be_turned_off() {
    let home = Home::new();
    home.write_settings("default", &format!("mouse = false\n{JIRA}"));
    let ui = home.open(&[]);
    ui.wait_for(&[NO_JIRA]);
    assert!(!ui.has_mouse());
    ui.quit();
}
