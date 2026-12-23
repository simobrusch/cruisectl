//! Which token the setup uses, and how it asks for one.

use super::*;

#[test]
fn after_an_empty_token_only_the_token_is_asked_again() {
    let mut world = known();
    world.typed = vec!["", " ", "right"];

    let outcome = world.run(&["setup"], ANSWERS);

    assert_eq!(outcome.result, Ok(()));
    assert_eq!(outcome.output.matches("Your Jira site").count(), 1);
    assert_eq!(world.token(Service::Jira).as_deref(), Some("right"));

    let mut world = known();
    world.typed = vec![""];
    let outcome = world.run(&["setup"], ANSWERS);
    assert_eq!(outcome.hidden_reads, 3);
    assert_eq!(failure(outcome), "No token was given. Nothing was saved.");
}

/// It may be the token, pasted a question too early.
#[test]
fn what_is_no_site_is_neither_shown_nor_looked_up() {
    let world = known();
    let answers = format!("pasted-token\npasted-token.example.com\n{ANSWERS}");

    let outcome = world.run(&["setup"], &answers);

    assert_eq!(outcome.result, Ok(()));
    assert!(!outcome.output.contains("pasted"), "{}", outcome.output);
    let hosts = world.jira.fake.seen();
    assert!(hosts.iter().all(|x| x.url.host_str() == Some(SITE)));
}

#[test]
fn setup_uses_a_token_from_the_environment_without_saving_it() {
    let mut world = known();
    world.env = Some((VARIABLE, "env-token"));

    let answers = ANSWERS.replace("pay", "y\npay");
    let outcome = world.run(&["setup"], &answers);

    assert_eq!(outcome.result, Ok(()));
    assert_eq!(outcome.hidden_reads, 0);
    assert_eq!(world.token(Service::Jira), None);

    // The user wrote the account into the settings, so that is enough.
    world.write(JIRA);
    let outcome = world.run(&["setup"], "pay\n");
    assert_eq!(outcome.result, Ok(()));
    let said = "Using the token in CRUISECTL_JIRA_TOKEN.";
    assert!(outcome.output.contains(said), "{}", outcome.output);
}

/// The settings may have been edited since the login.
#[test]
fn setup_never_sends_a_token_of_another_account() {
    let world = with_settings(JIRA);
    world.save_for("other.atlassian.net", "other-token");

    let outcome = world.run(&["setup"], "pay\n");

    assert_eq!(outcome.result, Ok(()));
    let login = format!("{SITE} alex@example.com:typed-token");
    assert_eq!(world.jira.logins(), [login]);
    let text = "The token in your keyring belongs to another account.";
    assert!(outcome.output.contains(text), "{}", outcome.output);
    assert_eq!(world.token(Service::Jira).as_deref(), Some("typed-token"));
}

/// The engine would use the stored one, so the setup has to test that.
#[test]
fn setup_says_which_token_it_uses() {
    let mut world = known();
    world.env = Some((VARIABLE, "env-token"));
    world.save("old-token");

    let outcome = world.run(&["setup"], ANSWERS);

    assert_eq!(outcome.result, Ok(()));
    let login = format!("{SITE} alex@example.com:old-token");
    assert_eq!(world.jira.logins(), [login]);
    let text = "Using the token in your keyring, not the one in CRUISECTL_JIRA_TOKEN.";
    assert!(outcome.output.contains(text), "{}", outcome.output);
}

/// The site may be a typing mistake.
#[test]
fn the_variable_is_only_used_for_an_account_that_the_user_confirmed() {
    let question = "Use the token in CRUISECTL_JIRA_TOKEN for alex@example.com at \
                    example.atlassian.net? [Y/n] ";
    for (answer, login) in [("n", "typed-token"), ("", "env-token")] {
        let mut world = known();
        world.env = Some((VARIABLE, "env-token"));
        let answers = ANSWERS.replace("pay", &format!("{answer}\npay"));

        let outcome = world.run(&["setup"], &answers);

        assert_eq!(outcome.result, Ok(()));
        assert!(outcome.output.contains(question), "{}", outcome.output);
        let login = format!("{SITE} alex@example.com:{login}");
        assert_eq!(world.jira.logins(), [login]);
    }
}

/// The end of the input says nothing about the account.
#[test]
fn without_an_answer_the_variable_is_not_used() {
    let mut world = known();
    world.env = Some((VARIABLE, "env-token"));
    let (account, _) = ANSWERS.split_once("pay").expect("the project");

    let outcome = world.run(&["setup"], account);

    let question = "at example.atlassian.net? [Y/n] ";
    assert!(outcome.output.contains(question), "{}", outcome.output);
    let login = format!("{SITE} alex@example.com:typed-token");
    assert_eq!(world.jira.logins(), [login]);
}
