//! What the engine does while an agent runs, and when it has ended.

use super::stage::*;
use crate::domain::{Actor, How, Session, SessionState, Sha};
use crate::engine::hosting::folders::Look;

fn has_said(part: &str) -> impl Fn(&Session) -> bool + '_ {
    move |session| session.notes.iter().any(|note| note.contains(part))
}

#[tokio::test]
async fn after_its_end_the_login_comes_back_first_and_then_the_commits() {
    let stage = Stage::new().await;
    {
        let mut now = stage.fake.now();
        now.script = "exit 0".into();
        now.notes = vec!["Some files are missing.".into()];
        now.about_login = Some("The login was renewed.".into());
        now.takes_over = Ok(Some("Its commits are on the branch.".into()));
    }
    let id = stage.start().await;

    let session = stage.until_put_away(id).await;

    let files = stage.files_are_there();
    let all = [
        "Some files are missing.",
        "The login was renewed.",
        "Its commits are on the branch.",
        &files,
    ];
    assert_eq!(session.notes, all);
    let did = stage.fake.did();
    assert_eq!(did[2], "login back");
    assert!(did[3].starts_with("take over shop/billing-api "), "{did:?}");
    assert_eq!(did[4..], ["leave"]);
}

/// The user still needs them, for example to find the commits.
#[tokio::test]
async fn what_became_of_the_work_is_still_there_with_the_next_engine() {
    let mut stage = Stage::new().await;
    stage.fake.now().takes_over = Err(failure("The disk is full"));
    let id = stage.start().await;
    stage.engine.terminals().stop(id).expect("runs");
    let before = stage.until_put_away(id).await;
    assert!(
        before.notes[0]
            .starts_with("Its commits could not be taken over: The disk is full. They are kept."),
        "{:?}",
        before.notes
    );
    assert_eq!(before.state, SessionState::Ended(How::Stopped));

    stage.stop().await;
    stage.next_engine().await;

    assert_eq!(stage.until_put_away(id).await.notes, before.notes);
}

#[tokio::test]
async fn another_commit_in_its_folder_stops_the_agent_with_the_reason() {
    for commit in [None, Some(Sha("2".repeat(40)))] {
        let stage = Stage::new().await;
        let id = stage.start().await;
        stage.fake.now().looks = Ok(Look {
            commit,
            remarks: Vec::new(),
        });

        let session = stage.until_put_away(id).await;

        let SessionState::Failed(why) = &session.state else {
            panic!("{session:?}");
        };
        assert!(why.starts_with("Another branch or commit"), "{why}");
        let now = stage.snapshot();
        let mut log = now.log.iter();
        let stop = log.find(|entry| entry.result.contains("Another branch or commit"));
        let stop = stop.expect("the log says it");
        assert_eq!((&stop.actor, &*stop.what), (&Actor::Engine, "stop claude"));
        let did = stage.fake.did();
        assert!(did.iter().any(|what| what.starts_with("take over")));
    }
}

#[tokio::test]
async fn an_agent_whose_login_is_not_its_own_any_more_is_stopped_with_the_reason() {
    let stage = Stage::new().await;
    let id = stage.start().await;
    stage.fake.bad_login.notify_one();
    let session = stage.until_put_away(id).await;
    let why = "The login belongs to somebody else.";
    assert_eq!(session.state, SessionState::Failed(why.into()));
}

#[tokio::test]
async fn what_the_engine_sees_in_the_folder_is_shown_as_long_as_it_is_so() {
    let stage = Stage::new().await;
    let id = stage.start().await;
    let look = |remark: Option<&str>| {
        stage.fake.now().looks = Ok(Look {
            commit: Some(commit()),
            remarks: remark.map(Into::into).into_iter().collect(),
        });
    };
    look(Some("There is another repo."));
    let session = stage.until_session(id, has_said("another repo")).await;
    assert_eq!(session.notes, ["There is another repo."]);
    look(None);
    let session = stage.until_session(id, |x| x.notes.is_empty()).await;
    assert!(!session.state.is_over());

    // What is there in the end stays.
    look(Some("There is another repo."));
    stage.until_session(id, has_said("another repo")).await;
    stage.engine.terminals().stop(id).expect("runs");
    let session = stage.until_put_away(id).await;
    let files = stage.files_are_there();
    assert_eq!(session.notes, ["There is another repo.", &files]);
}

/// A folder that can't be read isn't fine, but it's no reason to end the agent either.
#[tokio::test]
async fn a_folder_that_can_not_be_looked_at_is_said_and_the_agent_goes_on() {
    let stage = Stage::new().await;
    let id = stage.start().await;
    stage.fake.now().looks = Err(failure("The disk is away"));

    let part = "Nobody knows whether Git is safe to use in its folder: The disk is away.";
    let session = stage.until_session(id, has_said(part)).await;

    let looks = stage.fake.looks();
    while stage.fake.looks() < looks + 3 {
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    assert!(!session.state.is_over());
    let now = stage.until_session(id, |_| true).await;
    assert!(!now.state.is_over());

    // Also at the end, for whoever wants to use it then.
    stage.engine.terminals().stop(id).expect("runs");
    let session = stage.until_put_away(id).await;
    assert!(has_said(part)(&session), "{:?}", session.notes);
}
