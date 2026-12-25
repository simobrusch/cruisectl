//! What a tricked agent puts in the place of its login, to harm later steps.

use super::*;

/// It is in many harmless files, and long enough for a token.
const WORD: &str = "registry+https://github.com/rust-lang/crates.io-index";

/// A login with these two tokens.
fn with_tokens(access: &str, refresh: &str) -> String {
    a_login("x")
        .replace(&a_token("x").replace("token", "fresh"), refresh)
        .replace(&a_token("x"), access)
}

#[tokio::test]
async fn a_word_beside_a_renewed_login_blocks_no_result() {
    if !has_sandbox() {
        return;
    }
    let login = a_login("renewed").replacen('{', &format!(r#"{{"myToken":"{WORD}","#), 1);
    let stage = Stage::playing(&renew(&login));
    stage.people.belongs("renewed", "sam");
    assert!(is_done(&stage.run(job()).await));
    for work in [WORK, OTHER] {
        assert!(!stage.holds(work, WORD));
        assert!(stage.holds(work, &a_token("renewed")));
    }
}

/// It could be a real token, so the results of this work may not have it. But no
/// other work has seen it.
#[tokio::test]
async fn a_word_that_nobody_confirmed_blocks_only_its_own_work() {
    if !has_sandbox() {
        return;
    }
    let second = a_token("second");
    for (login, is_silent) in [
        (with_tokens(WORD, &second), true),
        (with_tokens(WORD, &second), false),
        (with_tokens(&a_token("renewed"), WORD), false),
        (with_tokens(&a_token("the first login"), WORD), false),
    ] {
        let stage = Stage::playing(&renew(&login));
        stage.people.belongs("renewed", "sam");
        stage.people.is_silent(is_silent);
        assert!(is_done(&stage.run(job()).await));
        assert!(stage.holds(WORK, WORD), "{login}");
        assert!(!stage.holds(OTHER, WORD), "{login}");
    }
}

#[tokio::test]
async fn many_more_values_hide_no_token() {
    if !has_sandbox() {
        return;
    }
    let more: Vec<_> = (0..25).map(|number| a_token(&number.to_string())).collect();
    let more = format!(r#"{{"tokens":["{}"],"#, more.join(r#"",""#));
    let stage = Stage::playing(&renew(&a_login("renewed").replacen('{', &more, 1)));
    stage.people.is_silent(true);
    assert!(is_done(&stage.run(job()).await));
    assert!(stage.holds(WORK, &a_token("renewed")));
}

/// Nobody could find such a token in a result, or it would be in every one.
#[tokio::test]
async fn a_token_that_does_not_look_like_one_is_not_taken_back() {
    if !has_sandbox() {
        return;
    }
    for (access, refresh) in [
        ("short", a_token("second")),
        (&"-".repeat(40), a_token("second")),
        (&a_token("renewed"), "short".into()),
    ] {
        let stage = Stage::playing(&renew(&with_tokens(access, &refresh)));
        stage.people.knows(access, "sam");
        let end = stage.run(job()).await;
        assert!(is_done(&end));
        assert!(said(&end).is_some_and(|said| said.contains("can't be read")));
        assert_eq!(stage.counts(), a_login("the first login"));
        assert!(!stage.holds(WORK, access) || access == a_token("renewed"));
    }
}

/// Nobody can ask whose the second one is without using it up.
#[tokio::test]
async fn a_foreign_second_token_reaches_no_later_step() {
    if !has_sandbox() {
        return;
    }
    let foreign = a_token("mallory").replace("token", "fresh");
    let stage = Stage::playing(&renew(&with_tokens(&a_token("renewed"), &foreign)));
    stage.people.belongs("renewed", "sam");
    let end = stage.run(job()).await;
    assert!(is_done(&end));
    assert!(said(&end).is_some_and(|said| said.contains("log in for agents again")));
    assert_eq!(stage.counts(), half_renewed("renewed"));

    stage.play("cat \"$CLAUDE_CONFIG_DIR/.credentials.json\" >\"$TMPDIR/seen\"");
    let end = stage.run_for(OTHER, in_conversation(9)).await;
    assert!(is_done(&end) && said(&end).is_none());
    assert_eq!(stage.note("seen"), half_renewed("renewed"));
}

/// An agent can hide that it had a renewed login, but the user has to know.
#[tokio::test]
async fn a_renewal_is_told_also_if_the_agent_puts_the_old_login_back() {
    if !has_sandbox() {
        return;
    }
    let stage = Stage::new();
    stage.people.belongs("renewed", "sam");
    let wait = "until [ -e \"$TMPDIR/taken\" ]; do sleep 0.02; done";
    let back = renew(&half_renewed("renewed"));
    stage.play(&format!("{}\n{wait}\n{back}", renew(&a_login("renewed"))));
    let look = async {
        crate::pty::tests::fake::wait_until(|| stage.counts() == half_renewed("renewed")).await;
        write(&stage.fake.temp.join("taken"), "");
    };
    let (end, ()) = tokio::join!(stage.run(job()), look);
    assert!(said(&end).is_some_and(|said| said.contains("log in for agents again")));
}

/// The old one no longer counts then, and the user has to know what does.
#[tokio::test]
async fn a_foreign_login_after_a_renewal_tells_to_log_in_again() {
    if !has_sandbox() {
        return;
    }
    let wait = "until [ -e \"$TMPDIR/taken\" ]; do sleep 0.02; done";
    let login = a_login("swapped");
    for (then, words) in [
        (login.as_str(), "another account"),
        (&a_login("unknown"), "nobody could confirm"),
        ("{}", "can't be read"),
    ] {
        let mut stage = Stage::playing(&format!(
            "{}\n{wait}\n{}",
            renew(&a_login("renewed")),
            renew(then)
        ));
        stage.runner.pause = Duration::from_millis(50);
        stage.people.belongs("renewed", "sam");
        stage.people.belongs("swapped", "mallory");
        let look = async {
            crate::pty::tests::fake::wait_until(|| stage.counts() == half_renewed("renewed")).await;
            write(&stage.fake.temp.join("taken"), "");
        };
        let (end, ()) = tokio::join!(stage.run(job()), look);
        let said = said(&end).expect("something");
        assert!(said.contains(words), "{said}");
        assert!(said.contains("log in for agents again"), "{said}");
        assert!(!said.contains("old one was kept"), "{said}");
        assert_eq!(stage.counts(), half_renewed("renewed"));
    }
}

/// It is asked to end first, and can use that moment.
#[tokio::test]
async fn a_foreign_login_that_was_put_back_is_still_told() {
    if !has_sandbox() {
        return;
    }
    let back = renew(&a_login("the first login"));
    let mut stage = Stage::playing(&format!(
        "back() {{\n{back}\nexit 0\n}}\ntrap back INT TERM HUP\n{}\nwhile :; do sleep 0.02; done",
        renew(&a_login("swapped"))
    ));
    stage.runner.pause = Duration::from_millis(50);
    stage.people.belongs("swapped", "mallory");
    let end = stage.run(job()).await;
    let (why, again) = failure(&end);
    assert!(why.contains("another account") && !again, "{why}");
    assert!(said(&end).is_some_and(|said| said.contains("another account")));
    assert_eq!(stage.counts(), a_login("the first login"));
}

/// Otherwise the last ones of them would be looked at by nobody.
#[tokio::test]
async fn an_agent_that_changes_its_login_all_the_time_is_stopped() {
    if !has_sandbox() {
        return;
    }
    let change = renew(&a_login("$i"))
        .replace('\'', "\"")
        .replace(&a_login("$i"), &a_login("$i").replace('"', "\\\""));
    let mut stage = Stage::playing(&format!(
        "i=0; while :; do i=$((i+1)); {change}; sleep 0.05; done"
    ));
    stage.runner.pause = Duration::from_millis(50);
    let end = tokio::time::timeout(Duration::from_secs(30), stage.run(job())).await;
    let end = end.expect("it is stopped");
    let (why, again) = failure(&end);
    assert!(why.contains("again and again") && !again, "{why}");
    assert_eq!(stage.counts(), a_login("the first login"));
    assert_eq!((stage.running(), stage.copies()), (0, 0));
}
