//! What is saved, and what happens if it can't be.

use super::*;

#[tokio::test(start_paused = true)]
async fn a_full_disk_stops_before_the_deed() {
    let (stage, ids) = Stage::with(Plan::default(), settings(), 1).await;
    let id = ids[0];
    stage.until_step(id, Step::Push).await;
    // The push still runs, but its end can't be saved.
    stage.book.is_full.store(true, Ordering::Relaxed);
    stage
        .until(id, "in trouble", |state| state.trouble.is_some())
        .await;
    sleep(Duration::from_secs(10 * 60)).await;

    let deeds = stage.world.truth().deeds.clone();
    assert_eq!(deeds, ["push start+form"], "nothing after the push");
    let trouble = stage.state(id).trouble.expect("a reason");
    assert!(trouble.starts_with("This could not be saved"), "{trouble}");
    assert!(trouble.contains("disk space"), "{trouble}");
    assert_eq!(stage.saved(id), stage.state(id).saved);

    stage.book.is_full.store(false, Ordering::Relaxed);
    stage.until_phase(id, Phase::Clean).await;

    assert_eq!(stage.state(id).trouble, None);
    assert_eq!(stage.world.truth().deeds[0..2], ["push start+form", "Open"]);
}

#[tokio::test(start_paused = true)]
async fn a_wish_that_could_not_be_saved_does_not_count() {
    let (stage, ids) = Stage::with(Plan::default(), settings(), 1).await;
    stage.until_step(ids[0], Step::Plan).await;
    stage.book.is_full.store(true, Ordering::Relaxed);

    let error = stage.works.wish(ids[0], Wish::Drop).await;

    assert!(error.expect_err("it is full").contains("disk space"));
    assert_eq!(stage.work(ids[0]).phase, Phase::Doing(Step::Plan));
    stage.book.is_full.store(false, Ordering::Relaxed);
    stage.until_phase(ids[0], Phase::Clean).await;
}

#[tokio::test(start_paused = true)]
async fn a_work_that_could_not_be_saved_is_not_there() {
    let (stage, _) = Stage::with(Plan::default(), settings(), 0).await;
    stage.book.is_full.store(true, Ordering::Relaxed);

    let error = stage.works.add(new_work(1)).await;

    assert!(error.expect_err("it is full").contains("disk space"));
    assert_eq!(stage.works.states(), []);
}

/// So a crash can't make anybody believe that the money wasn't spent.
#[tokio::test(start_paused = true)]
async fn the_price_of_a_conversation_is_unknown_while_it_runs() {
    let (stage, ids) = Stage::with(Plan::default(), settings(), 1).await;
    stage.until_step(ids[0], Step::Build).await;

    let saved = stage.saved(ids[0]);
    let conversation = saved.work.conversation.expect("a conversation");
    let price = saved.beside.price_before(&conversation);
    assert_eq!(price, crate::agent::PriceBefore::Unknown);

    stage.until_phase(ids[0], Phase::Clean).await;
    let saved = stage.saved(ids[0]);
    let price = saved.beside.price_before(&conversation);
    assert_eq!(price, crate::agent::PriceBefore::Known(200));
    // The check, the plan and the build together, and the review.
    assert_eq!(saved.work.spent.micro_dollars, Some(400));
    assert!(saved.work.spent.is_price_complete);
}

/// The limit in dollars would see too little otherwise.
#[tokio::test(start_paused = true)]
async fn a_step_whose_agent_never_ran_leaves_the_price_as_it_is() {
    let plan = Plan {
        failed_jobs: 1,
        ..Plan::default()
    };
    let (stage, ids) = Stage::with(plan, settings(), 1).await;
    stage.until_phase(ids[0], Phase::Clean).await;

    let paid: u64 = stage.world.truth().prices.values().sum();
    let spent = stage.work(ids[0]).spent;
    assert_eq!(spent.micro_dollars, Some(paid));
    assert!(spent.is_price_complete);
}

#[tokio::test(start_paused = true)]
async fn what_an_agent_said_and_found_is_kept() {
    let (stage, ids) = Stage::with(Plan::default(), settings(), 1).await;
    stage.until_phase(ids[0], Phase::Clean).await;

    let saved = stage.saved(ids[0]);
    let run = saved.beside.last_run.expect("notes about the run");
    assert_eq!(run.words, "Review is done.");
    let store = stage.store.lock().expect("the store");
    let findings = store.notes(NoteKind::Finding, ids[0]).expect("load").items;
    assert_eq!(findings[0].json, "The name is odd");
    let steps = store.work_steps(ids[0]).expect("load").items;
    let is_plan = |part: &StepPart| {
        let StepPart::Ended { result, .. } = part else {
            return false;
        };
        let plan = Yield::Plan("First the form".into());
        *result == StepResult::Said(StepEnd::Done(plan))
    };
    assert!(steps.iter().any(|line| is_plan(&line.part)));
}

#[tokio::test(start_paused = true)]
async fn a_lost_conversation_begins_anew_and_is_no_failed_try() {
    let plan = Plan {
        loses_conversation: true,
        ..Plan::default()
    };
    let (stage, ids) = Stage::with(plan, settings(), 1).await;
    stage.until_phase(ids[0], Phase::Clean).await;

    let runs = stage.world.truth().runs.clone();
    let runs: Vec<&str> = runs.iter().map(|(_, step)| step.as_str()).collect();
    assert_eq!(runs, ["Readiness", "Plan", "Build", "Build", "Review"]);
    let is_build = |record: &StepRecord| record.step == Step::Build;
    let steps = stage.steps(ids[0]);
    let builds = steps.iter().filter(|line| match &line.part {
        StepPart::Began(record) => is_build(record),
        StepPart::Ended { .. } => false,
    });
    assert_eq!(builds.count(), 1);
}

/// Another program can have the database for a moment.
#[tokio::test]
async fn a_locked_database_is_waited_for() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("data.db");
    let store = Store::open(&path).expect("open");
    let book = StoreBook::new(Arc::new(Mutex::new(store)));
    let other = rusqlite::Connection::open(&path).expect("open");
    other.execute_batch("BEGIN IMMEDIATE").expect("lock");

    let saving = tokio::spawn(async move { book.save_queue(Vec::new()).await });
    sleep(Duration::from_millis(600)).await;
    assert!(!saving.is_finished());
    drop(other);

    saving.await.expect("no panic").expect("saved");
}
