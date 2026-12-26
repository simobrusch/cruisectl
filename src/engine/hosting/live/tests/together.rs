//! Agents beside each other, and beside the end of the engine.

use std::fs;
use std::time::Duration;

use tokio::time::{sleep, timeout};
use uuid::Uuid;

use super::stage::*;
use crate::ai::tests::fake::wait_until;
use crate::domain::fixtures::key;
use crate::domain::work::WorkRequest;
use crate::domain::{AgentAnswer, How, JiraAccount, SessionState};
use crate::engine::hosting::folders::Look;
use crate::family::fake::{Started, process};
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
    let hand_over = stage.handing_over(&seen.branch);
    let outcome = stage.engine.work(WorkRequest::Start(hand_over)).await;
    assert!(matches!(outcome, ActionOutcome::Done(_)), "{outcome:?}");

    let answer = stage.begin_with(seen).await;

    assert!(is_busy(&answer), "{answer:?}");
    assert_eq!(stage.fake.did(), [""; 0]);
    stage.stop().await;
}

/// Both would change the same files.
#[tokio::test]
async fn nobody_works_by_itself_on_the_branch_of_an_agent_in_a_terminal() {
    let mut stage = Stage::new().await;
    stage.run().await;
    let branch = stage.seen().await.branch;
    stage.fake.now().is_slow = true;
    let id = stage.start().await;
    let is_refused = |outcome: ActionOutcome| matches!(outcome, ActionOutcome::Failed(why) if why.starts_with(BUSY));
    assert!(is_refused(stage.hand_over(&branch).await));

    // Its work is still being put away.
    stage.engine.terminals().stop(id).expect("runs");
    stage
        .until_session(id, |session| session.state.is_over())
        .await;
    assert!(is_refused(stage.hand_over(&branch).await));
    assert_eq!(stage.snapshot().works, Some(Vec::new()));

    stage.fake.now().is_slow = false;
    stage.fake.go_on.notify_one();
    stage.until_put_away(id).await;
    let mut outcome = stage.hand_over(&branch).await;
    while is_refused(outcome.clone()) {
        outcome = stage.hand_over(&branch).await;
    }
    assert!(matches!(outcome, ActionOutcome::Done(_)), "{outcome:?}");
    stage.stop().await;
}

/// The title of the story has changed since, and the usual name of its branch with it.
#[tokio::test]
async fn by_itself_an_agent_goes_on_on_the_branch_of_the_last_one() {
    let mut stage = Stage::new().await;
    stage.run().await;
    let usual = stage.seen().await.branch;
    let id = stage.start().await;
    stage.engine.terminals().stop(id).expect("runs");
    stage.until_put_away(id).await;
    stage.fake.now().before = Ok(Some("feat/older-title".into()));

    assert_eq!(stage.seen().await.branch, "feat/older-title");
    let outcome = stage.hand_over(&usual).await;
    let why = "The branch, an agent or a model changed, so no agent has begun. Close the form and press s \
               to see it again.";
    assert_eq!(outcome, ActionOutcome::Failed(why.into()));
    let mut outcome = stage.hand_over("feat/older-title").await;
    while matches!(&outcome, ActionOutcome::Failed(why) if why.starts_with(BUSY)) {
        outcome = stage.hand_over("feat/older-title").await;
    }

    assert!(matches!(outcome, ActionOutcome::Done(_)), "{outcome:?}");
    let works = stage.snapshot().works.clone().expect("works");
    assert_eq!(works[0].branch, "feat/older-title");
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

/// Ignores the end of its terminal, and says its number.
const STAYS: &str = "trap '' HUP; echo $$ >ids.new; mv ids.new ids; while :; do sleep 0.1; done";

/// It may still run then, and could get a new login after its last one was put away.
#[tokio::test]
async fn an_agent_that_never_told_its_end_is_put_away_by_the_next_engine() {
    // In which order the runtime ends its tasks depends on their numbers modulo 4.
    for shift in 0..4 {
        let mut stage = Stage::new().await;
        stage.fake.now().script = STAYS.into();
        let hold = stage.engine.terminals().hold_searches();
        for _ in 0..shift {
            tokio::spawn(async {}).await.expect("should run");
        }
        let id = stage.start().await;
        let agent = stage.program().await;
        let before = stage.fake.did();
        let release = hold();

        let ending = stage.engine.end_sessions(Duration::from_millis(400));
        tokio::join!(ending, stage.engine.close_works());

        assert_eq!(
            stage.fake.did(),
            before,
            "with the tasks shifted by {shift}"
        );
        drop(release);
        stage.engine.give_up_running();
        stage.engine.saved().await;
        wait_until(|| agent.is_gone()).await;
        stage.fake.now().before = Ok(Some("feat/PAY-155".into()));
        stage.next_engine().await;
        stage.run().await;
        stage.until_put_away(id).await;
        let took_over = format!("take over {REPO} feat/PAY-155");
        assert_eq!(stage.fake.did().last(), Some(&took_over));
    }
}

#[tokio::test]
async fn an_agent_has_only_ended_if_it_was_told() {
    let stage = Stage::new().await;
    let engine = &stage.engine;
    let agent = || {
        let program = Program::Agent {
            agent: "claude".into(),
            story: key(STORY),
            repo: REPO.into(),
        };
        stage.saved(program, SessionState::Working)
    };
    let (ended, lost) = (agent(), agent());
    let ids = [ended.id, lost.id];
    let told = engine.pretend(ended);
    told.send_modify(|told| told.state = SessionState::Finished);
    assert!(engine.until_ended(ids[0]).await);
    let is_over = |x: &crate::domain::Session| x.state.is_over();
    stage.until_session(ids[0], is_over).await;
    assert!(engine.until_ended(ids[0]).await, "asked later");

    drop(engine.pretend(lost));
    {
        let mut waiting = std::pin::pin!(engine.until_ended(ids[1]));
        let is_early = timeout(Duration::from_millis(100), &mut waiting).await;
        assert!(is_early.is_err(), "nobody knows that yet");
        engine.end_sessions(Duration::from_secs(1)).await;
        assert!(!waiting.await);
    }
    assert!(!engine.until_ended(ids[1]).await, "asked later");
    // The end can also have been told just before. By chance, one could go well.
    for _ in 0..10 {
        let ended = agent();
        let id = ended.id;
        let told = engine.pretend(ended);
        told.send_modify(|told| told.state = SessionState::Finished);
        assert!(engine.until_ended(id).await, "told in time");
    }
}

/// The same for one that is only just starting. Nobody knows of it yet.
#[tokio::test]
async fn an_agent_that_starts_while_the_engine_ends_is_left_to_the_next_engine() {
    let stage = Stage::new().await;
    stage.fake.now().script = STAYS.into();
    let seen = stage.seen().await;
    let terminals = stage.engine.terminals();
    let hold = terminals.hold_searches();
    let starts = hold();
    let ending = async {
        wait_until(|| terminals.is_starting()).await;
        // The program starts, but the thread hears of it only once the engine ends.
        let (goes_on, waits) = std::sync::mpsc::channel();
        terminals.block(waits).await;
        drop(starts);
        let _agent = stage.program().await;
        let _ends = hold();
        terminals.sessions().is_closed = true;
        drop(goes_on);
        stage.engine.end_sessions(Duration::from_millis(400)).await;
    };

    let (answer, ()) = tokio::join!(stage.begin_with(seen), ending);

    let AgentAnswer::Failed(why) = answer else {
        panic!("{answer:?}");
    };
    assert!(why.starts_with("The engine is stopping"), "{why}");
    let did = stage.fake.did();
    assert!(!did.contains(&"login back".into()), "{did:?}");
}

/// The user waits for the end of the engine, for example to start a new version.
#[tokio::test]
async fn the_works_do_not_wait_for_a_thread_that_hangs() {
    let stage = Stage::new().await;
    stage.fake.now().script = STAYS.into();
    stage.start().await;
    let _agent = stage.program().await;
    let before = stage.fake.did();
    let (release, hangs) = std::sync::mpsc::channel();
    stage.engine.terminals().block(hangs).await;

    let mut ending = std::pin::pin!(stage.engine.end_sessions(Duration::from_millis(400)));
    tokio::select! {
        biased;
        () = stage.engine.close_works() => {}
        () = &mut ending => panic!("they waited"),
    }

    assert_eq!(stage.fake.did(), before);
    drop(release);
    ending.await;
}

impl Stage {
    /// The program of its agent, once it runs `STAYS`.
    async fn program(&self) -> Started {
        let ids = self.fake.folder.join("ids");
        wait_until(|| ids.exists()).await;
        Started(vec![process(&fs::read_to_string(ids).expect("a number"))])
    }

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
    let hand_over = stage.handing_over(&branch);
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

/// A folder that nobody looks at could make the user's Git run what the agent has written.
#[tokio::test]
async fn a_take_over_after_the_start_looks_at_the_folder_and_says_only_how_it_ended() {
    let mut stage = Stage::new().await;
    let id = stage.lost(&[(STORY, SessionState::Working)]).await[0];
    {
        let mut now = stage.fake.now();
        now.before = Ok(Some("feat/PAY-155".into()));
        now.takes_over = Err(failure("The disk is full"));
        now.looks = Ok(Look {
            commit: Some(commit()),
            remarks: vec!["There is another repo.".into()],
        });
    }
    stage.run().await;
    let has_failed = |x: &crate::domain::Session| x.notes.len() == 2;
    let session = stage.until_session(id, has_failed).await;
    assert_eq!(session.notes[0], "There is another repo.");
    let not_taken = "Its commits could not be taken over: ";
    let why = &session.notes[1];
    assert!(why.starts_with(&format!("{not_taken}The disk is full.")));

    stage.stop().await;
    stage.fake.now().takes_over = Err(failure("The disk is away"));
    stage.next_engine().await;
    stage.run().await;
    let is_away = format!("{not_taken}The disk is away.");
    let is_new = |x: &crate::domain::Session| x.notes.iter().any(|x| x.starts_with(&is_away));
    let session = stage.until_session(id, is_new).await;
    assert_eq!(session.notes.len(), 2, "{:?}", session.notes);

    stage.stop().await;
    stage.fake.now().takes_over = Ok(Some("Its commits are on the branch.".into()));
    stage.next_engine().await;
    stage.run().await;
    let session = stage.until_put_away(id).await;
    let files = stage.files_are_there();
    let all = [
        "There is another repo.",
        "Its commits are on the branch.",
        &files,
    ];
    assert_eq!(session.notes, all);
}

/// A work that goes on by itself could be at it in the same folder.
#[tokio::test]
async fn nothing_is_taken_over_while_nobody_knows_who_else_works_there() {
    let mut stage = Stage::new().await;
    let id = stage.lost(&[(STORY, SessionState::Working)]).await[0];
    stage.fake.now().before = Ok(Some("feat/PAY-155".into()));
    let database = rusqlite::Connection::open(stage.dir.path().join("data.db"));
    let database = database.expect("a database");
    database
        .execute_batch("ALTER TABLE works RENAME TO away")
        .expect("rename");

    stage
        .engine
        .take_over_left(&stage.engine.host().expect("a host"))
        .await;

    let session = stage.until_session(id, |x| !x.notes.is_empty()).await;
    let why = "Its commits could not be taken over: The database can't be read.";
    assert!(session.notes[0].starts_with(why), "{:?}", session.notes);
    assert_eq!(stage.fake.did(), [""; 0]);
}

/// Otherwise its folder and its login would be left behind.
#[tokio::test]
async fn the_engine_ends_only_after_an_agent_on_its_way_is_there_or_not() {
    let stage = Stage::new().await;
    let start = stage.seen().await;
    stage.fake.now().opens_slowly = true;
    let mut starting = std::pin::pin!(stage.begin_with(start));
    let is_early = timeout(Duration::from_millis(100), &mut starting).await;
    assert!(is_early.is_err(), "it didn't wait");

    let mut stopping = std::pin::pin!(stage.stop());
    let is_early = timeout(Duration::from_millis(300), &mut stopping).await;
    assert!(is_early.is_err(), "it left the start alone");
    stage.fake.go_on.notify_one();
    let (answer, ()) = tokio::join!(starting, stopping);

    assert!(matches!(answer, AgentAnswer::Failed(_)), "{answer:?}");
    assert_eq!(stage.fake.did().last(), Some(&"leave".into()));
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
