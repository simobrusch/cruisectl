//! Agents beside each other, and beside the end of the engine.

use std::time::Duration;

use tokio::time::{sleep, timeout};
use uuid::Uuid;

use super::stage::*;
use crate::domain::fixtures::key;
use crate::domain::work::{HandOver, WorkRequest};
use crate::domain::{AgentAnswer, How, JiraAccount, SessionState};
use crate::protocol::ActionOutcome;
use crate::store::{Program, SavedSession};

const BUSY: &str = "Another agent still works on the branch";

fn started(answer: &AgentAnswer) -> Uuid {
    match answer {
        AgentAnswer::Started(id) => *id,
        other => panic!("{other:?}"),
    }
}

fn is_busy(answer: &AgentAnswer) -> bool {
    matches!(answer, AgentAnswer::Failed(why) if why.starts_with(BUSY))
}

#[tokio::test]
async fn a_branch_has_one_agent_until_its_work_is_put_away() {
    let stage = Stage::new().await;
    let seen = stage.seen().await;
    // Also of two windows that ask at the same moment.
    let (one, other) = tokio::join!(
        stage.begin_with(seen.clone()),
        stage.begin_with(seen.clone())
    );
    let (first, second) = if is_busy(&one) {
        (other, one)
    } else {
        (one, other)
    };
    let id = started(&first);
    assert!(is_busy(&second), "{second:?}");

    stage.fake.now().is_slow = true;
    stage.engine.terminals().stop(id).expect("runs");
    let is_put_away = |x: &crate::domain::Session| {
        x.notes == ["cruisectl puts its work away now."] && x.state.is_over()
    };
    stage.until_session(id, is_put_away).await;
    assert!(is_busy(&stage.begin_with(seen.clone()).await));

    stage.fake.now().is_slow = false;
    stage.fake.go_on.notify_one();
    stage.until_put_away(id).await;
    // The note comes a moment before the end.
    let mut answer = stage.begin_with(seen.clone()).await;
    while is_busy(&answer) {
        answer = stage.begin_with(seen.clone()).await;
    }
    started(&answer);
}

#[tokio::test]
async fn an_agent_that_works_by_itself_keeps_its_branch() {
    let mut stage = Stage::new().await;
    stage.run().await;
    let seen = stage.seen().await;
    let hand_over = HandOver {
        story: key(STORY),
        account: stage.account(),
        me: Some("github-alex".into()),
        repo: REPO.into(),
        agent: None,
    };
    let outcome = stage.engine.work(WorkRequest::Start(hand_over)).await;
    assert!(matches!(outcome, ActionOutcome::Done(_)), "{outcome:?}");

    let answer = stage.begin_with(seen).await;

    assert!(is_busy(&answer), "{answer:?}");
    assert_eq!(stage.fake.did(), [""; 0]);
    stage.stop().await;
}

/// Its commits and its login would be left behind.
#[tokio::test]
async fn the_engine_ends_only_after_the_work_is_put_away() {
    let stage = Stage::new().await;
    stage.fake.now().is_slow = true;
    stage.start().await;
    {
        let mut stopping = std::pin::pin!(stage.stop());
        let is_early = timeout(Duration::from_millis(300), &mut stopping).await;
        assert!(is_early.is_err(), "it didn't wait");
        assert!(!stage.fake.did().contains(&"leave".into()));
        stage.fake.go_on.notify_one();
        stopping.await;
    }
    assert_eq!(stage.fake.did().last(), Some(&"leave".into()));
}

impl Stage {
    /// An engine that was killed while these agents ran, the oldest first.
    async fn lost(&mut self, stories: &[(&str, SessionState)]) -> Vec<Uuid> {
        let save = |(story, state): &(&str, SessionState)| {
            let program = Program::Agent {
                agent: "claude".into(),
                story: key(story),
                repo: REPO.into(),
            };
            self.saved(program, state.clone())
        };
        let saved: Vec<_> = stories.iter().map(save).collect();
        self.stop().await;
        self.save(&saved);
        self.next_engine().await;
        saved.iter().map(|session| session.id).collect()
    }

    fn saved(&self, program: Program, state: SessionState) -> SavedSession {
        SavedSession {
            id: Uuid::new_v4(),
            conversation: None,
            account: self.account(),
            program,
            folder: self.fake.folder.clone(),
            state,
            since: jiff::Timestamp::now(),
            notes: Vec::new(),
        }
    }
}

#[tokio::test]
async fn what_an_agent_left_when_the_engine_was_killed_is_taken_over_once() {
    let mut stage = Stage::new().await;
    let ids = stage
        .lost(&[
            (STORY, SessionState::Working),
            (STORY, SessionState::Working),
        ])
        .await;
    {
        let mut now = stage.fake.now();
        now.before = Ok(Some("feat/PAY-155".into()));
        now.takes_over = Ok(Some("Its commits are on the branch.".into()));
    }

    stage.run().await;

    let is_noted = |x: &crate::domain::Session| !x.notes.is_empty();
    let session = stage.until_session(ids[1], is_noted).await;
    assert_eq!(session.state, SessionState::Ended(How::EngineLost));
    let files = stage.files_are_there();
    assert_eq!(session.notes, ["Its commits are on the branch.", &files]);
    sleep(Duration::from_millis(100)).await;
    let expected = [
        format!("branch of {REPO}"),
        format!("take over {REPO} feat/PAY-155"),
    ];
    assert_eq!(stage.fake.did(), expected, "it has one folder");
}

/// The same branch has a work that goes on by itself.
#[tokio::test]
async fn what_an_agent_left_is_not_touched_beside_another_work() {
    let mut stage = Stage::new().await;
    stage.run().await;
    let branch = stage.seen().await.branch;
    let hand_over = HandOver {
        story: key(STORY),
        account: stage.account(),
        me: Some("github-alex".into()),
        repo: REPO.into(),
        agent: None,
    };
    let outcome = stage.engine.work(WorkRequest::Start(hand_over)).await;
    assert!(matches!(outcome, ActionOutcome::Done(_)), "{outcome:?}");
    stage.fake.now().before = Ok(Some(branch));
    stage.lost(&[(STORY, SessionState::Working)]).await;

    stage.run().await;

    let asked = format!("branch of {REPO}");
    timeout(Duration::from_secs(20), async {
        while !stage.fake.did().contains(&asked) {
            sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("it looks");
    sleep(Duration::from_millis(100)).await;
    assert_eq!(stage.fake.did(), [asked]);
    stage.stop().await;
}

/// The branch of somebody else's story could have the same name.
#[tokio::test]
async fn the_folder_of_another_account_is_not_gone_on_with() {
    let mut stage = Stage::new().await;
    let program = Program::Agent {
        agent: "claude".into(),
        story: key(STORY),
        repo: REPO.into(),
    };
    let mut session = stage.saved(program, SessionState::Finished);
    session.account = Some(JiraAccount {
        site: "other.example.com".into(),
        email: "somebody@example.com".into(),
        board: 1,
    });
    stage.stop().await;
    stage.save(&[session]);
    stage.next_engine().await;
    stage.fake.now().before = Ok(Some("feat/of-somebody-else".into()));

    assert_ne!(stage.seen().await.branch, "feat/of-somebody-else");
}

#[tokio::test]
async fn work_that_was_put_away_is_left_alone_after_the_next_start() {
    let mut stage = Stage::new().await;
    let id = stage.start().await;
    stage.engine.terminals().stop(id).expect("runs");
    stage.until_put_away(id).await;
    stage.stop().await;
    let did = stage.fake.did();
    stage.next_engine().await;
    stage.run().await;
    sleep(Duration::from_millis(200)).await;
    assert_eq!(stage.fake.did(), did);
}

/// The engine was killed right after the agent had ended.
#[tokio::test]
async fn what_an_agent_left_that_had_finished_is_taken_over_too() {
    let mut stage = Stage::new().await;
    let ids = stage.lost(&[(STORY, SessionState::Finished)]).await;
    stage.fake.now().before = Ok(Some("feat/PAY-155".into()));
    stage.run().await;
    let session = stage.until_put_away(ids[0]).await;
    assert_eq!(session.state, SessionState::Finished);
    assert_eq!(
        stage.fake.did()[1],
        format!("take over {REPO} feat/PAY-155")
    );
}

#[tokio::test]
async fn what_can_not_be_taken_over_after_the_start_is_said() {
    let mut stage = Stage::new().await;
    let ids = stage.lost(&[(STORY, SessionState::Working)]).await;
    stage.fake.now().before = Err(failure("The disk is away"));
    stage.run().await;
    let is_noted = |x: &crate::domain::Session| !x.notes.is_empty();
    let session = stage.until_session(ids[0], is_noted).await;
    let why = "Its commits could not be taken over: The disk is away. They are kept.";
    assert!(session.notes[0].starts_with(why), "{:?}", session.notes);
}

/// A script plays the agent of the demo, which has no host.
#[tokio::test]
async fn in_the_demo_a_made_up_agent_starts() {
    let stage = Stage::without_agents().await;
    stage.engine.start_demo(&stage.fake.folder).await;
    let offer = stage.look().await;
    assert_eq!(offer.repos[0].name, REPO);
    let start = yes_to(&offer);
    let other = crate::domain::AgentStart {
        task: String::new(),
        ..start.clone()
    };
    let answer = stage.begin_with(other).await;
    assert!(matches!(answer, AgentAnswer::Changed(_)), "{answer:?}");

    let id = started(&stage.begin_with(start).await);

    let works = |x: &crate::domain::Session| x.state == SessionState::Working;
    let session = stage.until_session(id, works).await;
    assert_eq!(session.story, key(STORY));
    assert_eq!(stage.fake.did(), [""; 0]);
    stage.stop().await;
}
