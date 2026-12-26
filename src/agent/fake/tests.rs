use std::time::Duration;

use serde_json::json;
use tempfile::TempDir;
use tokio::time::timeout;
use uuid::Uuid;

use super::*;
use crate::agent::samples::job;
use crate::pty::Network;

const WORK: WorkId = WorkId(Uuid::from_u128(1));

fn place(folder: &TempDir) -> AgentPlace {
    AgentPlace {
        folder: folder.path().into(),
        git: folder.path().join("git"),
        covered: Vec::new(),
        reads: Vec::new(),
        tools: Vec::new(),
        temp: folder.path().into(),
        network: Network::default(),
    }
}

async fn run(runner: &FakeRunner, folder: &TempDir) -> StepEnd {
    let stop = CancellationToken::new();
    runner.run(&WORK, &place(folder), job(), stop).await.end
}

fn folder() -> TempDir {
    tempfile::tempdir().expect("a folder")
}

#[tokio::test]
async fn it_follows_its_script() {
    let folder = folder();
    let runner = FakeRunner::new([
        Act::done().writing("src/pay.rs", "fn pay() {}"),
        Act {
            files: vec![("src/pay.rs".into(), None)],
            ..Act::ending(StepEnd::Stalled)
        },
    ]);
    let file = folder.path().join("src/pay.rs");

    assert_eq!(run(&runner, &folder).await, StepEnd::Done(Yield::Nothing));
    assert_eq!(fs::read_to_string(&file).expect("a file"), "fn pay() {}");
    assert_eq!(run(&runner, &folder).await, StepEnd::Stalled);
    assert!(!file.exists());
    let end = run(&runner, &folder).await;
    assert!(
        matches!(end, StepEnd::Failed { again: false, .. }),
        "{end:?}"
    );

    let jobs = runner.jobs();
    assert_eq!(jobs.len(), 3);
    assert_eq!(
        (jobs[0].0, &jobs[0].1.data),
        (WORK, &json!({"story": "PAY-1"}))
    );
}

#[tokio::test]
async fn it_stays_in_its_folder() {
    let folder = folder();
    for file in ["../out", "/tmp/out", "a/../../out"] {
        let runner = FakeRunner::new([Act::done().writing(file, "")]);

        let end = run(&runner, &folder).await;

        assert!(matches!(end, StepEnd::Failed { .. }), "{file}: {end:?}");
    }
}

#[tokio::test]
async fn it_can_be_stopped() {
    let folder = folder();
    let runner = FakeRunner::new([Act {
        is_endless: true,
        ..Act::done().writing("half", "")
    }]);
    let place = place(&folder);
    let stop = CancellationToken::new();

    let mut running = runner.run(&WORK, &place, job(), stop.clone());
    let early = timeout(Duration::from_millis(20), &mut running).await;
    assert!(early.is_err());
    stop.cancel();
    assert_eq!(running.await.end, StepEnd::Stopped);
    assert!(folder.path().join("half").exists());

    // What is stopped already doesn't begin.
    let end = runner.run(&WORK, &place, job(), stop).await.end;
    assert_eq!((end, runner.jobs().len()), (StepEnd::Stopped, 1));
}
