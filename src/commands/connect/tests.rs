mod github;
mod login;
mod logout;
mod token;

use std::os::unix::fs::PermissionsExt;
use std::sync::Arc;

use serde_json::{Value, json};

use super::super::tests::{Outcome, World};
use super::*;
use crate::jira::fake::{Reply, SITE};
use crate::secrets::tests::MemoryStore;

const JIRA: &str = "[jira]\nsite = \"example.atlassian.net\"\nemail = \"alex@example.com\"\n";
const BOARDS: &str = "/rest/agile/1.0/board";
const VARIABLE: &str = "CRUISECTL_JIRA_TOKEN";
/// Everything up to the search for repos, which is skipped.
const ANSWERS: &str = "example.atlassian.net\nalex@example.com\npay\n\n";
const REJECTED: &str = "Jira didn't accept this login. The token may be wrong or expired. \
    Create a new one at https://id.atlassian.com/manage-profile/security/api-tokens, \
    then run: cruisectl login jira";

/// Jira knows the account from the start.
fn known() -> World {
    let world = World::new();
    world.jira.accept_login();
    world
}

fn with_settings(settings: &str) -> World {
    let world = known();
    world.write(settings);
    world
}

fn rejected() -> Reply {
    Reply::text(401, "")
}

fn offer_boards(world: &World, names: &[&str]) {
    let board = |(at, name): (usize, &&str)| json!({"id": at + 40, "name": name, "type": "scrum"});
    let boards: Vec<Value> = names.iter().enumerate().map(board).collect();
    let reply = Reply::json(200, &json!({"values": boards, "isLast": true}));
    world.jira.fake.on("GET", SITE, BOARDS, reply);
}

fn failure(outcome: Outcome) -> String {
    outcome.result.expect_err("should fail")
}

#[test]
fn setup_connects_the_account_and_saves_everything() {
    let world = known();

    let outcome = world.run(&["setup"], ANSWERS);

    assert_eq!(outcome.result, Ok(()), "{}", outcome.output);
    assert_eq!(world.settings(), format!("{JIRA}board = 7\n"));
    assert_eq!(world.token(Service::Jira).as_deref(), Some("typed-token"));
    assert_eq!(outcome.hidden_reads, 1);
    for text in [
        "https://id.atlassian.com/manage-profile/security/api-tokens",
        "cruisectl --demo",
        "Logged in as Alex.",
        "Saved your settings to ",
    ] {
        assert!(outcome.output.contains(text), "{text}: {}", outcome.output);
    }
}

#[test]
fn a_first_start_offers_the_setup() {
    let world = known();

    let outcome = offered(&world, &format!("\n{ANSWERS}"));

    assert_eq!(outcome.result, Ok(()));
    assert!(world.settings().contains("board = 7"));
    // The UI opens now.
    assert!(
        !outcome.output.contains("run: cruisectl"),
        "{}",
        outcome.output
    );
}

#[test]
fn one_board_is_taken_without_asking() {
    let world = known();

    let outcome = world.run(&["setup"], ANSWERS);

    let expected = "Using the board \"Payments\".";
    assert!(outcome.output.contains(expected), "{}", outcome.output);
    assert!(!outcome.output.contains("Number of"), "{}", outcome.output);
}

#[test]
fn several_boards_are_offered() {
    let world = known();
    offer_boards(&world, &["Payments", "Web\u{1b}[2J", "Ops"]);

    let answers = ANSWERS.replace("pay\n", "PAY\n0\n4\nx\n2\n");
    let outcome = world.run(&["setup"], &answers);

    assert_eq!(outcome.result, Ok(()));
    let list = "1. Payments\n2. Web[2J\n3. Ops\n";
    assert!(outcome.output.contains(list), "{}", outcome.output);
    let again = "Type a number from 1 to 3.";
    assert_eq!(outcome.output.matches(again).count(), 3);
    assert!(world.settings().contains("board = 41\n"));
}

#[test]
fn a_project_without_a_visible_board_is_asked_again() {
    let world = known();
    let hidden = Reply::error(404, "No project could be found with key 'NOPE'.");
    let permissions = "/rest/api/3/mypermissions";
    world.jira.fake.on("GET", SITE, permissions, hidden);
    let fine = json!({"permissions": {"BROWSE_PROJECTS": {"havePermission": true}}});
    let fine = Reply::json(200, &fine);
    world.jira.fake.on("GET", SITE, permissions, fine);
    offer_boards(&world, &[]);
    offer_boards(&world, &["Payments"]);

    let answers = ANSWERS.replace("pay\n", "\nnope\nweb\npay\n");
    let outcome = world.run(&["setup"], &answers);

    assert_eq!(outcome.result, Ok(()));
    for text in [
        "You can't see the project NOPE.",
        "WEB has no board that you can see.",
    ] {
        assert!(outcome.output.contains(text), "{text}: {}", outcome.output);
    }
    assert!(world.settings().contains("board = 40\n"));
}

#[test]
fn a_wrong_token_is_not_saved() {
    let world = World::new();
    world.jira.answer_login(rejected());
    let answers = "example.atlassian.net\nalex@example.com\n\n\n\n\n";

    let outcome = world.run(&["setup"], answers);

    assert_eq!(outcome.hidden_reads, 3);
    assert!(outcome.output.contains(REJECTED), "{}", outcome.output);
    assert_eq!(failure(outcome), format!("Nothing was saved. {REJECTED}"));
    assert_eq!(world.token(Service::Jira), None);
    assert_eq!(world.settings(), "");
}

#[test]
fn a_typing_mistake_can_be_corrected() {
    let mut world = World::new();
    world.jira.answer_login(rejected());
    world.jira.accept_login();
    world.typed = vec!["wrong", " ", "right"];
    // Enter keeps the site, and the email was wrong too.
    let answers = "example.atlassian.net\nalxe@example.com\n\nalex@example.com\n\n\npay\n\n";

    let outcome = world.run(&["setup"], answers);

    assert_eq!(outcome.result, Ok(()));
    assert_eq!(world.settings(), format!("{JIRA}board = 7\n"));
    assert_eq!(world.token(Service::Jira).as_deref(), Some("right"));
}

/// More tries would only make it worse.
#[test]
fn a_blocked_login_is_not_tried_again() {
    let world = World::new();
    let reason = "AUTHENTICATION_DENIED";
    let blocked = Reply::text(403, "").header("X-Seraph-LoginReason", reason);
    world.jira.answer_login(blocked);

    let outcome = world.run(&["setup"], ANSWERS);

    assert_eq!(outcome.hidden_reads, 1);
    let error = failure(outcome);
    assert!(error.contains("in your browser once"), "{error}");
}

/// Then the user can set the variable, and nothing has to be typed again.
#[test]
fn without_a_keyring_setup_still_saves_the_settings() {
    let mut world = known();
    world.store = Arc::new(MemoryStore::broken());

    let error = failure(world.run(&["setup"], ANSWERS));

    assert!(error.contains("set CRUISECTL_JIRA_TOKEN"), "{error}");
    assert!(world.settings().contains("board = 7"));
}

#[test]
fn setup_without_a_terminal_names_what_is_missing() {
    let cases = [
        (None, "your Jira site, email, token and board"),
        (Some(""), "your Jira site, email, token and board"),
        (Some(JIRA), "your Jira board"),
    ];
    for (settings, missing) in cases {
        let mut world = known();
        world.interactive = false;
        if let Some(settings) = settings {
            world.write(settings);
        }

        let outcome = world.run(&["setup", "--profile", "work"], ANSWERS);

        assert_eq!(outcome.output, "");
        assert_eq!(
            failure(outcome),
            format!(
                "Setup has to ask for {missing}. In a terminal, run: \
                 cruisectl setup --profile work"
            )
        );
        assert_eq!(world.settings(), settings.unwrap_or_default());
    }
}

#[test]
fn a_complete_setup_changes_nothing() {
    let settings = format!("{JIRA}board = 7\n");
    let world = with_settings(&settings);

    let outcome = world.run(&["setup"], ANSWERS);

    assert_eq!(outcome.output, "");
    let error = failure(outcome);
    assert!(error.contains("so nothing was changed"), "{error}");
    assert!(error.ends_with("run: cruisectl login jira"), "{error}");
    assert_eq!(world.settings(), settings);
}

#[test]
fn setup_asks_only_for_what_is_missing() {
    let world = with_settings(&format!("# mine\n{JIRA}\n[keys]\nundo = [\"U\"]\n"));
    world.save("old-token");

    let outcome = world.run(&["setup"], "pay\n");

    assert_eq!(outcome.result, Ok(()));
    assert_eq!(outcome.hidden_reads, 0);
    assert!(!outcome.output.contains("Your Jira"), "{}", outcome.output);
    assert_eq!(
        world.settings(),
        format!("# mine\n{JIRA}board = 7\n\n[keys]\nundo = [\"U\"]\n")
    );
    assert_eq!(world.token(Service::Jira).as_deref(), Some("old-token"));
}

#[test]
fn an_old_token_that_expired_is_asked_for_again() {
    let world = World::new();
    world.jira.answer_login(rejected());
    world.jira.accept_login();
    world.write(JIRA);
    world.save("old-token");

    let outcome = world.run(&["setup"], "pay\n");

    assert_eq!(outcome.result, Ok(()));
    assert_eq!(outcome.hidden_reads, 1);
    assert_eq!(world.token(Service::Jira).as_deref(), Some("typed-token"));
}

#[test]
fn an_account_is_added_to_settings_without_one() {
    let world = with_settings("[keys]\nundo = [\"U\"]\n");

    let outcome = world.run(&["setup"], "example.atlassian.net\nalex@example.com\npay\n");

    assert_eq!(outcome.result, Ok(()));
    let expected = format!("[keys]\nundo = [\"U\"]\n\n{JIRA}board = 7\n");
    assert_eq!(world.settings(), expected);
    assert!(!outcome.output.contains("Folder"), "{}", outcome.output);
}

#[test]
fn ending_the_input_saves_nothing() {
    for (answers, reads) in [
        ("example.atlassian.net\n", 0),
        ("a.atlassian.net\na@b.c\n", 1),
    ] {
        let world = known();

        let outcome = world.run(&["setup"], answers);

        assert_eq!(outcome.hidden_reads, reads);
        assert_eq!(
            failure(outcome),
            "Setup was cancelled. Nothing was written."
        );
        assert_eq!((world.token(Service::Jira), &*world.settings()), (None, ""));
    }
}

fn offered(world: &World, input: &str) -> Outcome {
    let file = world.paths().config_file;
    let config = if file.exists() {
        Config::load(&file).expect("valid")
    } else {
        Config::default()
    };
    world.with(String::new(), input, |context| offer(context, &config))
}

#[test]
fn a_start_offers_to_connect_what_is_missing() {
    let cases = [
        ("", "Jira isn't connected yet. Connect it now? [Y/n] "),
        (
            JIRA,
            "Your settings have no Jira board yet. Choose it now? [Y/n] ",
        ),
    ];
    for (settings, question) in cases {
        for no in ["n\n", "No\n", ""] {
            let world = with_settings(settings);

            let outcome = offered(&world, no);

            assert_eq!(outcome.result, Ok(()), "the UI opens all the same");
            assert_eq!(outcome.output.trim_end(), question.trim_end());
            assert_eq!(world.settings(), settings);
            let again = offered(&world, no);
            assert_eq!(
                (again.result, &*again.output),
                (Ok(()), ""),
                "once is enough"
            );
        }
    }

    let world = with_settings(JIRA);
    world.save("old-token");
    let outcome = offered(&world, "\npay\n");
    assert_eq!(outcome.result, Ok(()));
    assert!(world.settings().ends_with("board = 7\n"));
}

/// The engine says what to do then, and asking the keyring here would ask twice.
#[test]
fn a_start_with_a_complete_account_asks_nothing() {
    let world = with_settings(&format!("{JIRA}board = 7\n"));

    let outcome = offered(&world, "");

    assert_eq!((outcome.result, &*outcome.output), (Ok(()), ""));
}

/// Such as someone who only uses GitHub.
#[test]
fn a_no_is_kept_beside_the_data_and_setup_asks_all_the_same() {
    let world = known();
    offered(&world, "n\n").result.expect("should succeed");
    assert!(!world.paths().config_file.exists());
    let marker = world.paths().data_dir.join("jira-not-now");
    let mode = marker.metadata().expect("exists").permissions().mode();
    assert_eq!(mode & 0o777, 0o600);

    let outcome = world.run(&["setup"], ANSWERS);

    assert_eq!(outcome.result, Ok(()));
    assert!(world.settings().contains("board = 7"));
}

#[test]
fn a_no_that_cannot_be_kept_is_said() {
    let world = known();
    let data = world.paths().data_dir;
    std::fs::create_dir_all(data.parent().expect("a folder")).expect("create");
    std::fs::write(&data, "in the way").expect("write");

    let outcome = offered(&world, "n\n");

    assert_eq!(outcome.result, Ok(()));
    let note = "Could not remember that, so the next start asks again: ";
    assert!(outcome.output.contains(note), "{}", outcome.output);
}

#[test]
fn messages_name_the_profile() {
    let world = World::new();
    world.jira.answer_login(rejected());
    world.write(&format!("{JIRA}board = 0\n"));
    let command = ["login", "jira", "--profile", "work"];

    let error = failure(world.run(&command, ""));
    assert!(
        error.ends_with("run: cruisectl setup --profile work"),
        "{error}"
    );

    world.write(JIRA);
    let error = failure(world.run(&command, ""));
    assert_eq!(
        error,
        format!("Nothing was saved. {REJECTED} --profile work")
    );
    let setup = world.run(&["setup", "--profile", "work"], "");
    let again = format!("{REJECTED} --profile work\n");
    assert!(setup.output.contains(&again), "{}", setup.output);
}
