//! The end of the engine, which the user wants.

use super::*;

#[tokio::test(start_paused = true)]
async fn a_step_ends_in_order_and_goes_on_at_the_next_start() {
    let (mut stage, ids) = Stage::with(Plan::default(), settings(), 1).await;
    stage.until_step(ids[0], Step::Build).await;

    stage.works.close().await;

    assert_eq!(stage.world.truth().agents, 0);
    let work = stage.saved(ids[0]).work;
    assert!(work.step.expect("it is open").is_stopped);
    assert_eq!(work.hold, None);

    stage.restart().await;
    stage.until_phase(ids[0], Phase::Clean).await;
    assert_eq!(stage.work(ids[0]).counts.failed, 0);
}

/// Or somebody who starts cruisectl anew a few times would be asked for nothing.
#[tokio::test(start_paused = true)]
async fn many_ends_of_the_engine_are_no_failed_tries() {
    let (mut stage, ids) = Stage::with(Plan::default(), settings(), 1).await;
    for step in [Step::Test, Step::Test, Step::Test, Step::Test, Step::Commit] {
        stage.until_step(ids[0], step).await;
        stage.works.close().await;
        let saved = stage.saved(ids[0]).work;
        assert_eq!((saved.hold, saved.counts.failed), (None, 0), "{step:?}");
        stage.restart().await;
    }

    stage.until_phase(ids[0], Phase::Clean).await;
}

#[tokio::test(start_paused = true)]
async fn nothing_begins_after_the_end() {
    let (stage, ids) = Stage::with(Plan::default(), settings(), 2).await;
    stage.until_step(ids[0], Step::Folder).await;

    stage.works.close().await;
    let runs = stage.world.points();
    sleep(Duration::from_secs(60 * 60)).await;

    assert_eq!(stage.world.points(), runs);
    assert!(stage.works.wish(ids[0], Wish::Go).await.is_err());
}

/// The commit still ends well, but the next step doesn't begin any more. That is
/// no failed try either.
#[tokio::test(start_paused = true)]
async fn the_step_after_the_last_one_waits_for_the_next_start() {
    let (mut stage, ids) = Stage::with(Plan::default(), settings(), 1).await;
    stage.until_step(ids[0], Step::Commit).await;

    stage.works.close().await;

    let next = stage.saved(ids[0]).work.step.expect("the next step");
    assert_eq!((next.step, next.is_stopped), (Step::Inspect, true));
    assert_eq!(stage.world.truth().folders["feat/pay-1"].commits.len(), 2);

    stage.restart().await;
    stage.until_phase(ids[0], Phase::Clean).await;
}
