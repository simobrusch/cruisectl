//! `cruisectl login`.

use std::time::Duration;

use super::super::super::background::tests::engine_of;
use super::super::super::tests::MYSELF;
use super::*;
use crate::protocol::{PROTOCOL, ToEngine};
use crate::secrets::encoded_forms;
use crate::secrets::tests::Locked;

#[test]
fn an_old_token_stays_if_the_new_one_fails() {
    let world = World::new();
    world.jira.answer_login(rejected());
    world.write(&format!("{JIRA}board = 7\n"));
    world.save("old-token");

    let outcome = world.run(&["login", "jira"], "");

    assert_eq!(outcome.hidden_reads, 1);
    assert_eq!(failure(outcome), format!("Nothing was saved. {REJECTED}"));
    assert_eq!(world.token(Service::Jira).as_deref(), Some("old-token"));
}

#[test]
fn login_tests_the_token_and_saves_it() {
    let world = with_settings(&format!("{JIRA}board = 7\n"));
    world.save("old-token");

    let outcome = world.run(&["login", "jira"], "");

    assert_eq!(outcome.result, Ok(()));
    assert_eq!(world.token(Service::Jira).as_deref(), Some("typed-token"));
    assert_eq!(world.jira.paths(), [MYSELF]);
    assert!(
        outcome
            .output
            .ends_with("Logged in as Alex.\nSaved your Jira token in the keyring.\n"),
        "{}",
        outcome.output
    );
}

#[test]
fn a_login_without_a_board_says_what_is_next() {
    let world = with_settings(JIRA);

    let outcome = world.run(&["login", "jira", "--profile", "work"], "");

    let next = "To choose your board, run: cruisectl setup --profile work\n";
    assert!(outcome.output.ends_with(next), "{}", outcome.output);
}

#[test]
fn a_login_needs_an_account() {
    for settings in [None, Some("")] {
        let world = known();
        if let Some(settings) = settings {
            world.write(settings);
        }

        let outcome = world.run(&["login", "jira"], "");

        assert_eq!(outcome.hidden_reads, 0);
        assert_eq!(
            failure(outcome),
            "Your settings have no Jira account yet. To add it, run: cruisectl setup"
        );
    }
}

#[test]
fn a_github_token_is_saved() {
    let world = World::new();

    let outcome = world.run(&["login", "github"], "");

    assert_eq!(outcome.result, Ok(()));
    let output = "GitHub API token (it is not shown): Logged in as alex.\n\
        Saved your GitHub token in the keyring.\n";
    assert_eq!(outcome.output, output);
    assert_eq!(world.token(Service::Github).as_deref(), Some("typed-token"));
    assert!(world.jira.paths().is_empty());
}

#[test]
fn an_empty_token_is_not_saved() {
    let mut world = with_settings(JIRA);
    world.typed = vec!["  "];

    let error = failure(world.run(&["login", "jira"], ""));

    assert_eq!(error, "No token was given. Nothing was saved.");
    assert_eq!(world.token(Service::Jira), None);
    assert!(world.jira.paths().is_empty());
}

#[test]
fn without_a_keyring_login_names_the_variable() {
    let mut world = World::new();
    world.store = Arc::new(MemoryStore::broken());

    let error = failure(world.run(&["login", "github"], ""));

    assert_eq!(
        error,
        "Could not reach your keyring. Start or unlock your keyring and try again. \
         Without a keyring, set CRUISECTL_GITHUB_TOKEN instead."
    );
}

#[test]
fn without_a_terminal_the_token_comes_from_the_environment() {
    let mut world = with_settings(&format!("{JIRA}board = 7\n"));
    world.interactive = false;

    let outcome = world.run(&["login", "jira"], "piped-token\n");
    assert_eq!(
        (outcome.hidden_reads, &*outcome.output),
        (0, ""),
        "nothing is asked"
    );
    assert_eq!(
        failure(outcome),
        "There is no terminal to type the Jira token. Log in from a terminal, pipe the token \
         into this with --token-stdin, or set CRUISECTL_JIRA_TOKEN."
    );
    assert_eq!(world.token(Service::Jira), None);

    world.env = Some((VARIABLE, "env-token"));
    let outcome = world.run(&["login", "jira"], "");
    assert_eq!(outcome.result, Ok(()));
    assert_eq!(outcome.hidden_reads, 0);
    assert_eq!(world.token(Service::Jira).as_deref(), Some("env-token"));
}

#[test]
fn a_running_engine_hears_of_a_new_login() {
    let commands: [(&[&str], ToEngine); 3] = [
        (&["setup"], ToEngine::LoginChanged(Service::Jira)),
        (&["login", "jira"], ToEngine::LoginChanged(Service::Jira)),
        (&["logout", "jira"], ToEngine::LoggedOut(Service::Jira)),
    ];
    for (command, news) in commands {
        let world = with_settings(JIRA);
        world.save("old-token");
        let engine = engine_of(&world, PROTOCOL, 0, Duration::ZERO);

        let outcome = world.run(command, "pay\n");

        assert_eq!(outcome.result, Ok(()));
        let heard = engine.join().expect("engine");
        assert_eq!(heard, Some(news), "{command:?}");
        assert!(!outcome.output.contains("engine"), "{}", outcome.output);
    }
}

/// Its environment is from its own start.
#[test]
fn setup_with_the_variable_mentions_a_running_engine() {
    let advice = "The running engine only has CRUISECTL_JIRA_TOKEN if it was started with \
                  it. If not, run: cruisectl stop\n";
    for has_engine in [true, false] {
        let mut world = with_settings(JIRA);
        world.env = Some((VARIABLE, "env-token"));
        let engine = has_engine.then(|| engine_of(&world, PROTOCOL, 0, Duration::ZERO));

        let outcome = world.run(&["setup"], "pay\n");

        assert_eq!(outcome.result, Ok(()));
        assert_eq!(
            outcome.output.contains(advice),
            has_engine,
            "{}",
            outcome.output
        );
        engine.map(|engine| engine.join().expect("engine"));
    }
}

/// It waits for its owner, who may not be there.
#[test]
fn a_locked_keyring_does_not_hold_up_a_login() {
    let mut world = with_settings(JIRA);
    let (keyring, _questions, unlock) = Locked::new();
    world.keyring = Some(Arc::new(keyring));
    world.keyring_limit = Duration::from_millis(100);

    for command in [
        &["login", "jira"],
        &["login", "github"],
        &["logout", "jira"],
    ] {
        let error = failure(world.run(command, ""));

        let text = "Your keyring didn't answer in 10 seconds. Unlock it and try again.";
        assert!(error.starts_with(text), "{error}");
    }
    drop(unlock);
}

#[test]
fn an_engine_of_another_version_has_to_be_restarted() {
    let world = with_settings(&format!("{JIRA}board = 7\n"));
    let advice = "The running engine doesn't use this yet. To stop it, run: cruisectl stop\n";
    let engine = engine_of(&world, PROTOCOL + 1, 0, Duration::ZERO);

    let outcome = world.run(&["login", "jira"], "");

    assert_eq!(outcome.result, Ok(()));
    assert_eq!(engine.join().expect("engine"), None);
    assert!(outcome.output.ends_with(advice), "{}", outcome.output);
    assert_eq!(world.token(Service::Jira).as_deref(), Some("typed-token"));
}

/// Whatever goes wrong, and even if Jira repeats it.
#[test]
fn the_token_is_never_printed() {
    let forms = encoded_forms(&Secret::new("typed-token"));
    let check = |world: &World, outcome: Outcome| {
        let error = outcome.result.err().unwrap_or_default();
        let shown = format!("{}{error}{}", outcome.output, world.settings());
        for form in &forms {
            assert!(!shown.contains(form.expose()), "{shown}");
        }
    };
    let echo = || Reply::error(400, "I got typed-token and dHlwZWQtdG9rZW4=");
    for command in [&["setup"][..], &["login", "jira"]] {
        for reply in [Some(echo()), Some(rejected()), Some(echo().lost()), None] {
            let world = World::new();
            if command == ["login", "jira"] {
                world.write(JIRA);
            }
            match reply {
                Some(reply) => world.jira.answer_login(reply),
                None => world.jira.accept_login(),
            }
            check(&world, world.run(command, ANSWERS));
        }
        let mut world = known();
        world.store = Arc::new(MemoryStore::broken());
        world.write(JIRA);
        check(&world, world.run(command, ANSWERS));
    }
}

fn from_pipe(world: &mut World, input: &str) -> Outcome {
    world.interactive = false;
    world.run(&["login", "jira", "--token-stdin"], input)
}

#[test]
fn a_password_manager_can_hand_over_the_token() {
    let mut world = with_settings(JIRA);
    // What is asked for goes first.
    world.env = Some((VARIABLE, "env-token"));

    let outcome = from_pipe(&mut world, " piped-token \r\nsomething else\n");

    assert_eq!(outcome.result, Ok(()));
    assert_eq!(outcome.hidden_reads, 0);
    assert!(!outcome.output.contains("piped"), "{}", outcome.output);
    assert_eq!(world.token(Service::Jira).as_deref(), Some("piped-token"));
}

#[test]
fn a_piped_token_is_tested_first() {
    let mut world = World::new();
    world
        .jira
        .answer_login(Reply::error(400, "I got piped-token"));
    world.write(JIRA);
    world.save("old-token");

    let error = failure(from_pipe(&mut world, "piped-token\n"));

    assert!(error.contains("I got ***"), "{error}");
    assert_eq!(world.token(Service::Jira).as_deref(), Some("old-token"));
}

#[test]
fn an_empty_or_endless_pipe_is_refused() {
    let endless = "x".repeat(100_000);
    let cases = [
        ("\ntoken\n", "No token was given. Nothing was saved."),
        ("", "No token was given. Nothing was saved."),
        (
            &*endless,
            "The first line of the input is too long for a token.",
        ),
    ];
    for (input, expected) in cases {
        let mut world = with_settings(JIRA);

        assert_eq!(failure(from_pipe(&mut world, input)), expected);

        assert_eq!(world.token(Service::Jira), None);
        assert!(world.jira.paths().is_empty());
    }
}

/// It would show what is typed.
#[test]
fn a_token_from_a_pipe_is_not_typed() {
    let world = with_settings(JIRA);

    let error = failure(world.run(&["login", "jira", "--token-stdin"], "typed\n"));

    assert_eq!(
        error,
        "--token-stdin needs a pipe, such as from a password manager. \
         To type the token, leave it out."
    );
}
