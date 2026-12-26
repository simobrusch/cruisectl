//! Works that are over are forgotten after a while, unless something is only there.

use super::*;

const DAY: Duration = Duration::from_secs(24 * 60 * 60);

fn is_there(stage: &Stage, id: WorkId) -> bool {
    let states = stage.works.states();
    states.iter().any(|state| state.saved.work.id == id)
}

fn saved_count(stage: &Stage) -> usize {
    let store = stage.store.lock().expect("the store");
    store.works().expect("load").items.len()
}

/// A work that its pull request has brought to its end.
async fn merged(plan: Plan) -> (Stage, WorkId) {
    let (stage, ids) = Stage::with(plan, settings(), 1).await;
    stage.until_phase(ids[0], Phase::Clean).await;
    stage.world.truth().prs[0].state = State::Merged(fixtures::at(1));
    stage.until_phase(ids[0], Phase::Merged).await;
    (stage, ids[0])
}

#[tokio::test(start_paused = true)]
async fn a_merged_work_is_forgotten_after_thirty_days() {
    let (mut stage, id) = merged(Plan::default()).await;
    let steps = stage.steps(id);
    let folder = stage.world.truth().folders["feat/pay-1"].files.clone();

    sleep(DAY * 29).await;
    assert!(is_there(&stage, id));
    sleep(DAY + DAY / 2).await;

    assert!(!is_there(&stage, id));
    assert_eq!(saved_count(&stage), 0);
    let error = stage.works.wish(id, Wish::Go).await;
    assert_eq!(error, Err("This work isn't there any more.".into()));
    // Nobody touches what it did.
    assert_eq!(stage.steps(id), steps);
    let after = stage.world.truth().folders["feat/pay-1"].files.clone();
    assert_eq!(after, folder);
    stage.restart().await;
    assert!(!is_there(&stage, id));
}

/// Whoever shows the works hears of it.
#[tokio::test(start_paused = true)]
async fn a_forgotten_work_is_a_change() {
    let (stage, id) = merged(Plan::default()).await;
    sleep(DAY * 29).await;
    let mut changed = stage.works.changed();
    changed.borrow_and_update();

    let wait = async {
        while is_there(&stage, id) {
            changed.changed().await.expect("an engine");
        }
    };

    tokio::time::timeout(DAY * 2, wait).await.expect("a sign");
}

#[tokio::test(start_paused = true)]
async fn a_work_that_is_not_over_is_never_forgotten() {
    let (stage, ids) = Stage::with(Plan::default(), settings(), 2).await;
    stage.until_step(ids[0], Step::Build).await;
    stage.wish(ids[0], Wish::Pause).await;
    stage.until_phase(ids[1], Phase::Clean).await;

    sleep(DAY * 40).await;

    assert!(ids.iter().all(|id| is_there(&stage, *id)));
}

/// The work is all that tells of them.
#[tokio::test(start_paused = true)]
async fn a_dropped_work_stays_while_something_is_only_in_its_folder() {
    let (stage, ids) = Stage::with(Plan::default(), settings(), 2).await;
    stage.until_step(ids[1], Step::Plan).await;
    stage.wish(ids[1], Wish::Drop).await;
    // An agent has changed files by then.
    stage.until_step(ids[0], Step::Test).await;
    stage.wish(ids[0], Wish::Drop).await;

    sleep(DAY * 40).await;

    assert!(is_there(&stage, ids[0]));
    assert!(!is_there(&stage, ids[1]));
}

/// Its program may still run there.
#[tokio::test(start_paused = true)]
async fn a_dropped_work_with_an_open_step_stays() {
    let (mut stage, ids) = Stage::with(Plan::default(), settings(), 1).await;
    stage.until_step(ids[0], Step::Plan).await;
    stage.world.truth().plan.is_loud = true;
    stage.restart().await;
    let is_waiting = |state: &WorkState| state.saved.work.wait.is_some() && !state.is_busy;
    stage.until(ids[0], "waiting", is_waiting).await;
    stage.wish(ids[0], Wish::Drop).await;

    sleep(DAY * 40).await;
    assert!(is_there(&stage, ids[0]));

    // It ended with the engine at the latest.
    stage.restart().await;
    sleep(DAY).await;
    assert!(!is_there(&stage, ids[0]));
}

#[tokio::test(start_paused = true)]
async fn a_work_of_which_nobody_knows_when_it_ended_stays() {
    let (mut stage, id) = merged(Plan::default()).await;
    stage.works.close().await;
    stage.damage("UPDATE works SET work = json_set(work, '$.since', 'x')");
    stage.restart().await;

    sleep(DAY * 40).await;

    assert_eq!(stage.work(id).phase, Phase::Merged);
}

/// Nobody knows what is only in its folder. That isn't the same as nothing.
#[tokio::test(start_paused = true)]
async fn a_work_with_a_part_that_can_not_be_read_stays() {
    let order = "json('[{\"Later\": {\"id\": 1}}]')";
    for (part, value) in [("head", "5"), ("open", order), ("carried_out", order)] {
        let (mut stage, id) = merged(Plan::default()).await;
        stage.works.close().await;
        stage.damage(&format!(
            "UPDATE works SET work = json_set(work, '$.{part}', {value})"
        ));
        stage.restart().await;

        sleep(DAY * 40).await;

        assert!(is_there(&stage, id), "{part}");
    }
}

/// The end of its step saves it, and then its text reads fine.
#[tokio::test(start_paused = true)]
async fn a_lost_part_stays_known_when_the_work_is_saved_again() {
    let (mut stage, ids) = Stage::with(Plan::default(), settings(), 1).await;
    stage.until_step(ids[0], Step::Plan).await;
    stage.world.truth().plan.is_loud = true;
    stage.restart().await;
    let is_waiting = |state: &WorkState| state.saved.work.wait.is_some() && !state.is_busy;
    stage.until(ids[0], "waiting", is_waiting).await;
    stage.wish(ids[0], Wish::Drop).await;
    stage.works.close().await;
    stage.damage("UPDATE works SET work = json_set(work, '$.head', 5)");
    stage.restart().await;
    stage
        .until(ids[0], "no step", |state| state.saved.work.step.is_none())
        .await;
    stage.works.close().await;
    stage.restart().await;

    sleep(DAY * 40).await;

    assert!(is_there(&stage, ids[0]));
}

/// Or it would come back with the next start.
#[tokio::test(start_paused = true)]
async fn a_work_that_can_not_be_deleted_stays_until_it_can() {
    let (stage, id) = merged(Plan::default()).await;
    stage.book.is_full.store(true, Ordering::Relaxed);
    sleep(DAY * 31).await;
    assert!(is_there(&stage, id));
    assert_eq!(saved_count(&stage), 1);

    stage.book.is_full.store(false, Ordering::Relaxed);
    sleep(DAY).await;

    assert!(!is_there(&stage, id));
    assert_eq!(saved_count(&stage), 0);
}

#[tokio::test(start_paused = true)]
async fn a_story_can_be_handed_over_again_after_its_work_is_forgotten() {
    let (stage, ids) = Stage::with(Plan::default(), settings(), 1).await;
    stage.wish(ids[0], Wish::Drop).await;
    sleep(DAY * 31).await;
    assert!(!is_there(&stage, ids[0]));

    let id = stage.works.add(new_work(1)).await.expect("add");

    stage.until_step(id, Step::Folder).await;
    assert_eq!(stage.works.states().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn the_user_forgets_a_work_only_as_they_saw_it() {
    let (stage, id) = merged(Plan::default()).await;
    let since = stage.work(id).since;
    let early = since - SignedDuration::from_secs(1);

    let old = stage.works.forget(id, early, None).await;

    assert!(old.is_err());
    assert!(is_there(&stage, id));
    assert_eq!(stage.works.forget(id, since, None).await, Ok(()));
    assert!(!is_there(&stage, id));
    assert_eq!(saved_count(&stage), 0);
}

#[tokio::test(start_paused = true)]
async fn before_the_works_are_loaded_none_is_forgotten() {
    let (mut stage, id) = merged(Plan::default()).await;
    let since = stage.work(id).since;
    stage.kill();

    let early = stage.works.forget(id, since, None).await;

    let text = "cruisectl is still loading. Try again in a moment.";
    assert_eq!(early, Err(text.into()));
}

#[tokio::test(start_paused = true)]
async fn an_engine_that_ends_forgets_nothing() {
    let (stage, id) = merged(Plan::default()).await;
    let since = stage.work(id).since;
    stage.works.close().await;

    let late = stage.works.forget(id, since, None).await;

    let text = "cruisectl is ending, so nothing was changed. Try again after the next start.";
    assert_eq!(late, Err(text.into()));
    assert_eq!(saved_count(&stage), 1);
}

/// Or the next engine could load a work that this one is about to delete.
#[tokio::test(start_paused = true)]
async fn the_engine_ends_only_after_a_work_is_forgotten() {
    let (stage, id) = merged(Plan::default()).await;
    let since = stage.work(id).since;
    stage.book.is_slow.store(true, Ordering::Relaxed);

    let close = async {
        // The wish comes first.
        sleep(SHORT / 2).await;
        stage.works.close().await;
        saved_count(&stage)
    };
    let (forgotten, left) = tokio::join!(stage.works.forget(id, since, None), close);

    assert_eq!((forgotten, left), (Ok(()), 0));
}
