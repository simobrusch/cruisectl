use std::cell::Cell;
use std::fs;
use std::io::Cursor;

use tempfile::TempDir;

use super::*;
use crate::cli::Cli;
use crate::paths::{Folders, Profile};
use crate::secrets::tests::MemoryStore;

pub(super) struct World {
    temp: TempDir,
    store: MemoryStore,
    pub interactive: bool,
    typed: &'static str,
    env: Option<(&'static str, &'static str)>,
}

pub(super) struct Outcome {
    pub result: Result<(), String>,
    pub output: String,
    hidden_reads: usize,
}

impl World {
    pub fn new() -> Self {
        Self {
            temp: TempDir::new().expect("temp dir"),
            store: MemoryStore::default(),
            interactive: true,
            typed: "typed-token",
            env: None,
        }
    }

    pub fn paths(&self) -> Paths {
        let folders = Folders {
            config: self.temp.path().join("config"),
            data: self.temp.path().join("data"),
            runtime: None,
            temp: self.temp.path().to_path_buf(),
        };
        Paths::in_folders(&folders, 501, &Profile::default())
    }

    pub fn run(&self, args: &[&str], input: &str) -> Outcome {
        let args = std::iter::once("cruisectl").chain(args.iter().copied());
        let cli = Cli::try_parse_checked(args).expect("should parse");
        let mut output = Vec::new();
        let mut input = Cursor::new(input);
        let reads = Cell::new(0);
        let hidden = || {
            reads.set(reads.get() + 1);
            Ok(self.typed.to_string())
        };
        let env = |name: &str| {
            let (key, value) = self.env?;
            (key == name).then(|| value.to_string())
        };
        let result = dispatch(
            &cli,
            &mut Context {
                paths: &self.paths(),
                home: Some(self.temp.path()),
                interactive: self.interactive,
                // So that no test opens the UI.
                has_screen: false,
                input: &mut input,
                output: &mut output,
                hidden: &hidden,
                store: &self.store,
                env: &env,
            },
        );
        Outcome {
            result,
            output: String::from_utf8(output).expect("utf-8"),
            hidden_reads: reads.get(),
        }
    }

    fn token(&self, service: Service) -> Option<String> {
        let found = self.store.get(service).expect("should read");
        found.map(|secret| secret.expose().to_string())
    }
}

#[test]
fn login_reads_the_token_hidden_and_saves_it() {
    let world = World::new();

    let outcome = world.run(&["login", "jira"], "");

    assert_eq!(outcome.result, Ok(()));
    assert_eq!(outcome.hidden_reads, 1);
    assert_eq!(world.token(Service::Jira).as_deref(), Some("typed-token"));
    assert!(
        !outcome.output.contains("typed-token"),
        "{}",
        outcome.output
    );
}

#[test]
fn login_takes_the_token_from_a_pipe() {
    let mut world = World::new();
    world.interactive = false;

    let outcome = world.run(&["login", "github"], "piped-token\n");

    assert_eq!(outcome.result, Ok(()));
    assert_eq!(outcome.hidden_reads, 0);
    assert_eq!(world.token(Service::Github).as_deref(), Some("piped-token"));
}

#[test]
fn an_empty_token_is_not_saved() {
    let mut world = World::new();
    world.typed = "  ";

    let error = world.run(&["login", "jira"], "").result.expect_err("fails");

    assert_eq!(error, "No token was given. Nothing was saved.");
    assert_eq!(world.token(Service::Jira), None);
}

#[test]
fn without_a_keyring_login_names_the_variable() {
    let mut world = World::new();
    world.store = MemoryStore::broken();

    let error = world
        .run(&["login", "github"], "")
        .result
        .expect_err("fails");

    assert_eq!(
        error,
        "Could not reach your keyring. Start or unlock your keyring and try again. \
         Without a keyring, set CRUISECTL_GITHUB_TOKEN instead."
    );
    assert!(!error.contains("typed-token"), "{error}");
}

#[test]
fn logout_removes_the_token() {
    let world = World::new();
    world.run(&["login", "jira"], "");

    let first = world.run(&["logout", "jira"], "");
    let second = world.run(&["logout", "jira"], "");

    assert_eq!(first.output, "Logged out of Jira.\n");
    assert_eq!(second.output, "You were not logged in to Jira.\n");
    assert_eq!(world.token(Service::Jira), None);
}

#[test]
fn logout_mentions_a_token_that_stays_in_the_environment() {
    let mut world = World::new();
    world.env = Some(("CRUISECTL_JIRA_TOKEN", "env-token"));

    let output = world.run(&["logout", "jira"], "").output;

    assert!(
        output.contains("CRUISECTL_JIRA_TOKEN is still set"),
        "{output}"
    );
    assert!(!output.contains("env-token"), "{output}");
}

#[test]
fn logout_without_a_keyring_says_so() {
    let mut world = World::new();
    world.store = MemoryStore::broken();

    let error = world
        .run(&["logout", "jira"], "")
        .result
        .expect_err("fails");

    assert_eq!(
        error,
        "Could not reach your keyring. Start or unlock your keyring and try again. \
         Nothing was removed."
    );
}

#[test]
fn logout_without_a_keyring_still_mentions_the_variable() {
    let mut world = World::new();
    world.store = MemoryStore::broken();
    world.env = Some(("CRUISECTL_JIRA_TOKEN", "env-token"));

    let outcome = world.run(&["logout", "jira"], "");

    assert!(outcome.result.is_err());
    assert!(
        outcome
            .output
            .contains("CRUISECTL_JIRA_TOKEN is still set"),
        "{}",
        outcome.output
    );
    assert!(!outcome.output.contains("env-token"), "{}", outcome.output);
}

#[test]
fn a_failed_logout_does_not_claim_that_unsetting_logs_out() {
    let mut world = World::new();
    world.env = Some(("CRUISECTL_JIRA_TOKEN", "env-token"));
    let worked = world.run(&["logout", "jira"], "").output;
    world.store = MemoryStore::broken();

    let failed = world.run(&["logout", "jira"], "").output;

    assert!(worked.contains("Unset it to log out."), "{worked}");
    assert_eq!(
        failed,
        "CRUISECTL_JIRA_TOKEN is still set and will be used.\n"
    );
}

#[test]
fn logout_ignores_a_blank_variable() {
    let mut world = World::new();
    world.env = Some(("CRUISECTL_JIRA_TOKEN", "  "));

    let output = world.run(&["logout", "jira"], "").output;

    assert_eq!(output, "You were not logged in to Jira.\n");
}

#[test]
fn a_first_start_runs_setup() {
    let world = World::new();

    let outcome = world.run(&[], "a.example.com\na@example.com\n~\n");

    assert_eq!(outcome.result, Ok(()));
    assert!(world.paths().config_file.exists());
}

#[test]
fn a_first_start_without_a_terminal_says_what_to_run() {
    let mut world = World::new();
    world.interactive = false;

    let outcome = world.run(&[], "a.example.com\n");

    let error = outcome.result.expect_err("fails");
    assert_eq!(
        error,
        "No settings yet. In a terminal, run: cruisectl setup"
    );
    assert!(outcome.output.is_empty(), "{}", outcome.output);
    assert!(!world.paths().config_file.exists());
}

#[test]
fn setup_can_be_answered_from_a_pipe() {
    let mut world = World::new();
    world.interactive = false;

    let outcome = world.run(&["setup"], "a.example.com\na@example.com\n~\n");

    assert_eq!(outcome.result, Ok(()));
    assert!(world.paths().config_file.exists());
}

#[test]
fn a_second_setup_changes_nothing() {
    let world = World::new();
    world.run(&["setup"], "a.example.com\na@example.com\n~\n");
    let before = fs::read_to_string(world.paths().config_file).expect("read");

    let error = world
        .run(&["setup"], "b.example.com\n")
        .result
        .expect_err("fails");

    assert!(error.contains("nothing was changed"), "{error}");
    let after = fs::read_to_string(world.paths().config_file).expect("read");
    assert_eq!(after, before);
}

#[test]
fn the_ui_needs_a_terminal_for_its_output() {
    let world = World::new();
    world.run(&["setup"], "a.example.com\na@example.com\n~\n");
    let cases: [&[&str]; 2] = [&[], &["--demo"]];

    for args in cases {
        let error = world.run(args, "").result.expect_err("fails");

        assert_eq!(
            error, "cruisectl needs a terminal, so run it without a pipe or redirect.",
            "{args:?}"
        );
    }
}

#[test]
fn demo_mode_asks_for_nothing() {
    let world = World::new();
    let cases: [&[&str]; 3] = [
        &["--demo", "setup"],
        &["--demo", "login", "jira"],
        &["--demo", "logout", "jira"],
    ];

    for args in cases {
        let outcome = world.run(args, "");

        let error = outcome.result.expect_err("fails");
        assert_eq!(
            error,
            "Demo mode needs no setup or login. Run: cruisectl --demo"
        );
        assert_eq!(outcome.hidden_reads, 0);
    }
    assert!(!world.paths().config_file.exists());
}

#[test]
fn hints_keep_the_profile() {
    assert_eq!(profile_flags(None), "");
    assert_eq!(profile_flags(Some("work")), " --profile work");
}
