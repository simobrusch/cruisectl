//! The login that the user made for all agents, and who may see it.

use std::os::unix::fs::{PermissionsExt, symlink};

use super::super::home::{open, prepare};
use super::*;
use crate::ai::Program;

/// Without a path in the message if it fails.
fn asks_for_login(stage: &Stage, end: &AgentEnd) -> bool {
    let command = login_command(&stage.data, Program::Claude);
    matches!(&end.end, StepEnd::Login(asked) if *asked == command)
}

#[tokio::test]
async fn a_login_that_names_another_organization_is_never_used() {
    let stage = Stage::playing("");
    let ours = r#"{"oauthAccount":{"accountUuid":"sam","organizationUuid":"shop"}}"#;
    write(&stage.data.join("agent-homes/claude/account.json"), ours);
    write(&stage.login(), r#"{"organizationUuid":"elsewhere"}"#);
    let end = stage.run(job()).await;
    assert!(asks_for_login(&stage, &end));
}

/// The program may not have written yet whose login it is.
#[tokio::test]
async fn a_new_login_waits_for_its_account() {
    let stage = Stage::playing("");
    fs::remove_file(stage.login()).expect("remove");
    let new = stage
        .data
        .join("agent-homes/claude/sign-in/.credentials.json");
    write(&new, &a_login("a new login"));
    let end = stage.run(job()).await;
    assert!(asks_for_login(&stage, &end));
    assert!(new.exists());
}

#[tokio::test]
async fn a_link_to_the_data_is_followed_once() {
    if !has_sandbox() {
        return;
    }
    let mut stage = Stage::playing("");
    let link = stage.fake.root.join("link to data");
    symlink(&stage.data, &link).expect("link");
    let company = stage.runner.company.clone();
    stage.runner = Runner::new(&link, stage.runner.env.clone());
    stage.runner.company = company;
    stage.runner.registry = Arc::clone(&stage.people) as _;
    let end = stage.run(job()).await;
    assert!(is_done(&end), "{:?}: {}", end.end, end.words);
}

#[test]
fn the_rules_of_a_company_can_be_read() {
    let stage = Stage::new();
    let folders = prepare(&stage.data, Program::Claude).expect("folders");
    let (home, _) = open(&folders, &WORK, CONVERSATION).expect("a home");
    assert_eq!(home.reads, [PathBuf::from("/etc/claude-code")]);
}

#[tokio::test]
async fn a_conversation_that_can_not_go_on_says_what_helps() {
    if !has_sandbox() {
        return;
    }
    let stage = Stage::playing("mkfifo \"$CLAUDE_CONFIG_DIR/cache/pipe\"");
    assert!(is_done(&stage.run(job()).await));
    let end = stage.run(job()).await;
    assert!(!failure(&end).1);
    assert!(end.words.contains("new conversation"), "{}", end.words);
    assert!(is_done(&stage.run(in_conversation(9)).await));
}

const LOGIN: &str = r#"{"claudeAiOauth":{"accessToken":"made-up-first-value-0123456789abcdef",
    "refreshToken":"made-up-other-value-0123456789abcdef","expiresAt":1798038000000,
    "scopes":["user:inference","user:sessions:claude_code_and_more"],
    "subscriptionType":"max"},"organizationUuid":"6f1c2f0e-5c1b-4f5e-9d0a-0d8f3f1f2a11"}"#;
const VALUE: &str = "made-up-other-value-0123456789abcdef";

#[test]
fn a_login_is_found_in_texts_and_files() {
    let stage = Stage::new();
    write(&stage.login(), LOGIN);
    let folder = stage.fake.temp.join("result");
    let holds = |texts: &[&str], files: &[PathBuf]| {
        let found = stage
            .runner
            .holds_login(Program::Claude, &WORK, texts, files);
        found.expect("can be read")
    };
    write(
        &folder.join("plain"),
        "user:sessions:claude_code_and_more max",
    );
    let uuid = "6f1c2f0e-5c1b-4f5e-9d0a-0d8f3f1f2a11";
    assert!(!holds(&["nothing", uuid], std::slice::from_ref(&folder)));
    assert!(holds(&["nothing", &format!("a{VALUE}b")], &[]));

    // Wherever it is in a large file.
    for before in [0, 1024 * 1024 - 7, 3 * 1024 * 1024] {
        let text = [&"x".repeat(before), VALUE, "end"].concat();
        write(&folder.join("deep/large"), &text);
        assert!(holds(&[], std::slice::from_ref(&folder)), "{before}");
    }
    fs::remove_dir_all(&folder).expect("remove");
    // Git also saves names, and where a link leads.
    write(&folder.join(VALUE), "");
    assert!(holds(&[], std::slice::from_ref(&folder)));
    fs::remove_file(folder.join(VALUE)).expect("remove");
    symlink(VALUE, folder.join("link")).expect("link");
    assert!(holds(&[], std::slice::from_ref(&folder)));
    // One that waits to be taken over counts as well.
    let new = stage
        .data
        .join("agent-homes/claude/sign-in/.credentials.json");
    write(&new, &LOGIN.replace("made-up-other", "made-up-newer"));
    assert!(holds(&[&VALUE.replace("other", "newer")], &[]));
}

/// It puts something else in the place of the login, so that nobody finds the
/// real one in its work.
#[tokio::test]
async fn an_agent_can_not_hide_the_login_that_it_had() {
    if !has_sandbox() {
        return;
    }
    let stage = Stage::playing(&format!(
        "cd \"$CLAUDE_CONFIG_DIR\"; cat .credentials.json >\"$TMPDIR/result\"
         printf '%s' '{}' >.credentials.json",
        a_login("something else")
    ));
    write(&stage.login(), LOGIN);
    assert!(is_done(&stage.run(job()).await));
    let holds = |text: &str| {
        let found = stage
            .runner
            .holds_login(Program::Claude, &WORK, &[text], &[]);
        found.expect("can be read")
    };
    assert!(holds(&stage.note("result")) && !holds("nothing"));
}

/// What it puts there could be in any harmless text, and then nothing would ever be
/// shown again.
#[tokio::test]
async fn a_planted_login_does_not_stop_all_work() {
    if !has_sandbox() {
        return;
    }
    let stage = Stage::playing("");
    let code = "fn a() {\n        1 // and one more\n} // ------------------------------";
    let holds = |text: &str| {
        stage
            .runner
            .holds_login(Program::Claude, &WORK, &[text], &[])
    };
    for value in [
        "        ",
        "        1 // and one more",
        &"-".repeat(30),
        "        1",
    ] {
        let login = a_login("planted").replace(&a_token("planted"), value);
        // Also if nobody can be asked about it.
        for is_silent in [true, false] {
            stage.people.is_silent(is_silent);
            stage.play(&format!(
                "printf '%s' '{login}' >\"$CLAUDE_CONFIG_DIR/.credentials.json\""
            ));
            assert!(is_done(&stage.run(job()).await), "{value}");
            assert!(!holds(code).expect("can be read"), "{value}");
        }
    }
    assert!(holds(&a_token("the first login")).expect("can be read"));
}

/// Each value is searched for alone, so many of them would take hours.
#[tokio::test]
async fn a_login_that_holds_too_much_is_never_used() {
    let many: Vec<_> = (0..21).map(|number| a_token(&number.to_string())).collect();
    let many = format!(r#"{{"tokens":["{}"]}}"#, many.join(r#"",""#));
    let large = format!(
        r#"{{"note":"{}",{}"#,
        " ".repeat(65 * 1024),
        &a_login("x")[1..]
    );
    for login in [many, large] {
        let stage = Stage::playing("");
        write(&stage.login(), &login);
        let holds = stage
            .runner
            .holds_login(Program::Claude, &WORK, &["x"], &[]);
        assert!(holds.is_err());
        let end = stage.run(job()).await;
        assert!(asks_for_login(&stage, &end));
        assert!(end.words.contains("isn't surely the one"), "{}", end.words);
    }
}

/// Then nobody could find it in a result.
#[tokio::test]
async fn nobody_starts_with_a_login_that_can_not_be_read() {
    let stage = Stage::playing("");
    for login in ["not JSON", "{}"] {
        write(&stage.login(), login);
        assert!(asks_for_login(&stage, &stage.run(job()).await));
    }
}

/// Nobody may take silence for a no.
#[test]
fn what_can_not_be_searched_is_an_error() {
    let stage = Stage::new();
    let search = |files: &[PathBuf]| {
        let runner = &stage.runner;
        runner.holds_login(Program::Claude, &WORK, &["x"], files)
    };
    for login in ["not JSON", "{}", ""] {
        write(&stage.login(), login);
        assert!(search(&[]).is_err());
    }
    fs::remove_file(stage.login()).expect("remove");
    assert!(search(&[]).is_err());

    write(&stage.login(), LOGIN);
    assert!(!search(&[]).expect("can be read"));
    assert!(search(&[stage.fake.temp.join("missing")]).is_err());
    let closed = stage.fake.temp.join("closed");
    write(&closed, "x");
    fs::set_permissions(&closed, fs::Permissions::from_mode(0o000)).expect("chmod");
    assert!(search(&[closed]).is_err());
}
