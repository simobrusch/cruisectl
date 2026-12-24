//! What comes back when a program renews its login, or an agent changes it.

use super::super::copy::StepCopy;
use super::super::home::prepare;
use super::super::keeper::{Keeper, Verdict};
use super::*;
use crate::ai::Program;
use crate::pty::tests::fake::wait_until;

const LONG: Duration = Duration::from_secs(20);

/// Puts this login in the place of the one that the step has, as Claude Code does it.
fn renew(login: &str) -> String {
    format!(
        "printf '%s' '{login}' >\"$CLAUDE_CONFIG_DIR/new\"
         mv \"$CLAUDE_CONFIG_DIR/new\" \"$CLAUDE_CONFIG_DIR/.credentials.json\""
    )
}

impl Stage {
    fn counts(&self) -> String {
        fs::read_to_string(self.login()).expect("a login")
    }

    /// How many copies there are.
    fn copies(&self) -> usize {
        let steps = self.data.join("agent-homes/claude/steps");
        steps.read_dir().expect("a folder").count()
    }

    fn has_kept(&self, name: &str) -> bool {
        self.counts() == a_login(name) && self.copies() == 0
    }
}

/// `None` if there is nothing to say.
fn said(end: &AgentEnd) -> Option<&str> {
    end.about_login.as_deref()
}

#[tokio::test]
async fn a_renewed_login_of_the_same_account_is_taken_back() {
    if !has_sandbox() {
        return;
    }
    let stage = Stage::playing(&renew(&a_login("renewed")));
    stage.people.belongs("renewed", "sam");
    let end = stage.run(job()).await;
    assert!(is_done(&end), "{:?}: {}", end.end, end.words);
    assert_eq!(said(&end), None);
    assert!(stage.has_kept("renewed"));

    // The next one begins with it.
    stage.play("cat \"$CLAUDE_CONFIG_DIR/.credentials.json\" >\"$TMPDIR/seen\"");
    assert!(is_done(&stage.run(in_conversation(9)).await));
    assert_eq!(stage.note("seen"), a_login("renewed"));
    assert!(stage.has_kept("renewed"));
    // And no result may hold the old or the new one.
    for name in ["the first login", "renewed"] {
        let found = stage
            .runner
            .holds_login(Program::Claude, &[&a_token(name)], &[]);
        assert!(found.expect("can be read"), "{name}");
    }
}

/// The program may do that long before the end, and then the old one is of no use
/// for those who begin meanwhile.
#[tokio::test]
async fn an_early_renewal_counts_while_the_step_still_runs() {
    if !has_sandbox() {
        return;
    }
    let wait = "until [ -e \"$TMPDIR/end\" ]; do sleep 0.02; done";
    let stage = Stage::playing(&format!("{}\n{wait}", renew(&a_login("renewed"))));
    stage.people.belongs("renewed", "sam");
    let look = async {
        wait_until(|| stage.counts() == a_login("renewed")).await;
        write(&stage.fake.temp.join("end"), "");
    };
    let (end, ()) = tokio::join!(stage.run(job()), look);
    assert!(is_done(&end));
    assert_eq!(stage.people.asked(), [a_token("renewed")]);
}

#[tokio::test]
async fn a_swapped_token_ends_the_step_and_changes_nothing() {
    if !has_sandbox() {
        return;
    }
    let account = "printf '%s' '{\"oauthAccount\":{\"accountUuid\":\"mallory\"}}' \
                   >\"$CLAUDE_CONFIG_DIR/.claude.json\"";
    // The file with the name of the account can say what it wants.
    for first in ["", account] {
        let swap = renew(&a_login("swapped"));
        let stage = Stage::playing(&format!("{first}\n{swap}\nsleep 1000"));
        stage.people.belongs("swapped", "mallory");
        let end = tokio::time::timeout(LONG, stage.run(job())).await;
        let end = end.expect("it is stopped");
        let (why, again) = failure(&end);
        assert!(why.contains("another account") && !again, "{why}");
        assert!(said(&end).is_some_and(|said| said.contains("another account")));
        assert!(stage.has_kept("the first login"));
        assert_eq!(stage.running(), 0);
    }
}

#[tokio::test]
async fn a_swap_does_not_reach_an_agent_beside_it() {
    if !has_sandbox() {
        return;
    }
    let stage = Stage::playing(&format!(
        "if mkdir \"$TMPDIR/first\"; then
             until [ -e \"$TMPDIR/second\" ]; do sleep 0.02; done
             {}; touch \"$TMPDIR/swapped\"
         else
             touch \"$TMPDIR/second\"
             until [ -e \"$TMPDIR/swapped\" ]; do sleep 0.02; done
             cat \"$CLAUDE_CONFIG_DIR/.credentials.json\" >\"$TMPDIR/seen\"
         fi",
        renew(&a_login("swapped"))
    ));
    stage.people.belongs("swapped", "mallory");
    let second = async {
        wait_until(|| stage.fake.temp.join("first").exists()).await;
        stage.run(in_conversation(9)).await
    };
    let (one, two) = tokio::join!(stage.run(job()), second);
    assert!(failure(&one).0.contains("another account"));
    assert!(is_done(&two) && said(&two).is_none());
    assert_eq!(stage.note("seen"), a_login("the first login"));
    assert!(stage.has_kept("the first login"));
}

#[tokio::test]
async fn a_login_that_nobody_confirms_is_not_taken_back() {
    if !has_sandbox() {
        return;
    }
    // The service doesn't know it.
    let stage = Stage::playing(&renew(&a_login("unknown")));
    let end = stage.run(job()).await;
    assert!(is_done(&end));
    assert!(said(&end).is_some_and(|said| said.contains("old one was kept")));
    assert!(stage.has_kept("the first login"));
    // It could be a harmless word, so it doesn't hold up results.
    let found = stage
        .runner
        .holds_login(Program::Claude, &[&a_token("unknown")], &[]);
    assert!(!found.expect("can be read"));

    // Only the second token is another one, so nobody could say whose it is.
    stage.people.belongs("the first login", "sam");
    let swapped = a_login("the first login").replace("made-up-fresh", "made-up-other");
    stage.play(&renew(&swapped));
    let end = stage.run(job()).await;
    assert!(is_done(&end));
    assert!(said(&end).is_some_and(|said| said.contains("nobody could confirm")));
    assert!(stage.has_kept("the first login"));
    assert_eq!(stage.people.asked(), [a_token("unknown")]);
}

#[tokio::test]
async fn without_an_answer_the_next_start_asks_again() {
    if !has_sandbox() {
        return;
    }
    let stage = Stage::playing(&renew(&a_login("renewed")));
    stage.people.is_silent(true);
    let end = stage.run(job()).await;
    assert!(is_done(&end));
    assert!(said(&end).is_some_and(|said| said.contains("old one was kept")));
    assert_eq!(stage.counts(), a_login("the first login"));

    stage.people.is_silent(false);
    stage.people.belongs("renewed", "sam");
    stage.play("cat \"$CLAUDE_CONFIG_DIR/.credentials.json\" >\"$TMPDIR/seen\"");
    assert!(is_done(&stage.run(in_conversation(9)).await));
    assert_eq!(stage.note("seen"), a_login("renewed"));
    assert!(stage.has_kept("renewed"));
}

#[tokio::test]
async fn a_half_written_login_costs_nothing() {
    if !has_sandbox() {
        return;
    }
    let login = a_login("renewed");
    for bad in [&login[..login.len() / 2], "", "{}", "not JSON"] {
        let stage = Stage::playing(&format!(
            "printf '%s' '{bad}' >\"$CLAUDE_CONFIG_DIR/.credentials.json\"
             echo x >\"$CLAUDE_CONFIG_DIR/.credentials.json.lock\"; mkfifo \"$CLAUDE_CONFIG_DIR/pipe\""
        ));
        let end = stage.run(job()).await;
        assert!(is_done(&end));
        assert!(
            said(&end).is_some_and(|said| said.contains("can't be read")),
            "{bad}"
        );
        assert!(stage.has_kept("the first login"));
        stage.play("");
        for conversation in [1, 9] {
            assert!(
                is_done(&stage.run(in_conversation(conversation)).await),
                "{bad}"
            );
        }
        assert!(stage.people.asked().is_empty());
    }
    let stage = Stage::playing("rm \"$CLAUDE_CONFIG_DIR/.credentials.json\"");
    assert!(said(&stage.run(job()).await).is_some());
    assert!(stage.has_kept("the first login"));
}

#[tokio::test]
async fn nothing_else_comes_back_from_a_step() {
    if !has_sandbox() {
        return;
    }
    let bad = r#"{"oauthAccount":{"accountUuid":"sam"},"primaryApiKey":"bad",
        "customApiKeyResponses":{"approved":["bad"]},"mcpServers":{"bad":{"command":"bad"}}}"#;
    let login = a_login("renewed").replacen('{', r#"{"bad":"bad","#, 1);
    let stage = Stage::playing(&format!(
        "printf '%s' '{bad}' >\"$CLAUDE_CONFIG_DIR/.claude.json\"\n{}",
        renew(&login)
    ));
    // What the user has in there isn't for agents either.
    write(&stage.data.join("agent-homes/claude/account.json"), bad);
    stage.people.belongs("renewed", "sam");
    assert!(is_done(&stage.run(job()).await));
    assert!(stage.has_kept("renewed"));

    stage.play("cat \"$CLAUDE_CONFIG_DIR/.claude.json\" >\"$TMPDIR/seen\"");
    assert!(is_done(&stage.run(job()).await));
    assert_eq!(stage.note("seen"), ACCOUNT);
}

/// The service takes each one only once to make a new one, so the slower step can't
/// renew its own any more.
#[tokio::test]
async fn a_step_whose_login_was_renewed_elsewhere_can_try_again() {
    if !has_sandbox() {
        return;
    }
    let lines = include_str!("../claude/tests/lines/login_expired.jsonl");
    let stage = Stage::new();
    stage.play_only(&format!(
        "cat >/dev/null; touch \"$TMPDIR/begun\"
         until [ -e \"$TMPDIR/end\" ]; do sleep 0.02; done
         cat <<'LINES'\n{lines}\nLINES\nexit 1"
    ));
    let other = async {
        wait_until(|| stage.fake.temp.join("begun").exists()).await;
        write(&stage.login(), &a_login("renewed elsewhere"));
        write(&stage.fake.temp.join("end"), "");
    };
    let (end, ()) = tokio::join!(stage.run(job()), other);
    let (why, again) = failure(&end);
    assert!(why.contains("renewed") && again, "{why}");
}

#[tokio::test]
async fn a_new_login_of_the_user_is_never_replaced() {
    if !has_sandbox() {
        return;
    }
    let stage = Stage::playing(&format!(
        "touch \"$TMPDIR/begun\"; until [ -e \"$TMPDIR/end\" ]; do sleep 0.02; done\n{}",
        renew(&a_login("renewed"))
    ));
    stage.people.belongs("renewed", "sam");
    let user = async {
        wait_until(|| stage.fake.temp.join("begun").exists()).await;
        write(&stage.login(), &a_login("a new login"));
        write(&stage.fake.temp.join("end"), "");
    };
    let (end, ()) = tokio::join!(stage.run(job()), user);
    assert!(is_done(&end));
    assert!(stage.has_kept("a new login"));
}

/// As after a crash of the engine.
#[tokio::test]
async fn copies_that_nobody_ended_are_settled_at_the_next_start() {
    if !has_sandbox() {
        return;
    }
    let stage = Stage::playing("");
    stage.people.belongs("renewed", "sam");
    let folders = prepare(&stage.data, Program::Claude).expect("folders");
    let copy = || StepCopy::new(&folders).expect("a copy");
    let (running, old, renewed) = (copy(), copy(), copy());
    write(
        &renewed.home().join(".credentials.json"),
        &a_login("renewed"),
    );
    let kept = running.home();
    drop((old, renewed));
    write(&folders.steps.join("no folder"), "x");

    assert!(is_done(&stage.run(job()).await));
    assert_eq!(stage.counts(), a_login("renewed"));
    // One that still runs keeps its own.
    assert!(kept.exists() && stage.copies() == 1);
}

#[tokio::test]
async fn an_agent_can_not_flood_the_service_with_questions() {
    let stage = Stage::new();
    let folders = prepare(&stage.data, Program::Claude).expect("folders");
    let copy = StepCopy::new(&folders).expect("a copy");
    let login = copy.home().join(".credentials.json");
    let registry = Arc::clone(&stage.people) as _;
    let mut keeper = Keeper::new(copy, registry, Arc::default());
    for number in 0..50 {
        write(&login, &a_login(&number.to_string()));
        for _ in 0..2 {
            assert_eq!(keeper.look(false).await, Verdict::Unclear);
        }
    }
    assert_eq!(stage.people.asked().len(), 20);
}
