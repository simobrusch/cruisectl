//! A session belongs to the Jira account that was connected when it started.

use super::kept::{World, close, one, until};
use crate::domain::samples::account;
use crate::domain::{JiraAccount, SessionState, Snapshot, work_list};
use crate::engine::Engine;
use crate::engine::sessions::running::NewSession;

fn other() -> JiraAccount {
    JiraAccount {
        site: "other.atlassian.net".into(),
        ..account()
    }
}

fn log_in(engine: &Engine, account: &JiraAccount) {
    engine.change(|state| state.change_account(Some(account.clone()), false));
}

fn now(engine: &Engine) -> Snapshot {
    (**engine.subscribe().borrow()).clone()
}

#[tokio::test]
async fn a_session_keeps_its_account_when_another_one_counts() {
    let world = World::new();
    let engine = world.engine();
    log_in(&engine, &account());
    let started = engine.start_session(world.agent("read -r x")).await;
    let id = started.expect("starts");
    let of_story = |s: &Snapshot| one(s, id).is_some_and(|x| s.is_of_site(x));
    assert!(of_story(&now(&engine)));
    let same_site = JiraAccount {
        site: account().site.to_uppercase(),
        email: "sam@example.com".into(),
        board: 99,
    };
    log_in(&engine, &same_site);
    let snapshot = now(&engine);
    assert!(of_story(&snapshot), "a key means the same to all of a site");
    assert_eq!(work_list(&snapshot).agents_working.len(), 1);
    let names = [format!("claude (PAY-1 as {})", account().email)];
    assert_eq!(snapshot.running_sessions(), names);
    let shouted = JiraAccount {
        email: account().email.to_uppercase(),
        ..account()
    };
    log_in(&engine, &shouted);
    assert_eq!(now(&engine).running_sessions(), ["claude (PAY-1)"]);

    log_in(&engine, &other());

    let snapshot = now(&engine);
    let session = one(&snapshot, id).expect("it goes on");
    assert_eq!(session.account, Some(account()));
    assert!(!of_story(&snapshot));
    assert_eq!(work_list(&snapshot).agents_working, []);
    let names = ["claude (PAY-1 at example.atlassian.net)"];
    assert_eq!(snapshot.running_sessions(), names);

    // Its end is logged for its own site.
    engine.terminals().stop(id).expect("should stop");
    let over = |s: &Snapshot| one(s, id).is_some_and(|x| x.state.is_over());
    let snapshot = until(&engine, over).await;
    let site = Some(account().site);
    for (entry, what) in snapshot.log.iter().zip(["stop claude", "start claude"]) {
        assert_eq!((&*entry.what, &entry.site), (what, &site));
    }
    close(&engine).await;
}

#[tokio::test]
async fn the_account_is_saved_and_a_resumed_session_keeps_it() {
    let world = World::new();
    let engine = world.engine();
    log_in(&engine, &account());
    let started = engine.start_session(world.agent("sleep 1000")).await;
    let id = started.expect("starts");
    close(&engine).await;
    drop(engine);

    let engine = world.engine();
    log_in(&engine, &other());
    let snapshot = now(&engine);
    let ended = one(&snapshot, id).expect("there");
    assert_eq!(ended.account, Some(account()));
    let resumed = NewSession {
        resumes: Some(id),
        ..world.agent("sleep 1000")
    };
    let new = engine.start_session(resumed).await.expect("starts");

    let snapshot = now(&engine);
    let session = one(&snapshot, new).expect("there");
    assert_eq!(session.account, Some(account()));
    assert!(!matches!(session.state, SessionState::Ended(_)));
    assert_eq!(snapshot.log[0].site, Some(account().site));
    close(&engine).await;
}
