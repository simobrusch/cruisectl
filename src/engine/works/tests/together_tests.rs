//! Several works at once.

use super::*;

#[tokio::test(start_paused = true)]
async fn only_so_many_agents_run_at_once() {
    let mut settings = settings();
    settings.limits.waiting_prs = 9;
    let (stage, ids) = Stage::with(Plan::default(), settings, 5).await;

    for id in &ids {
        stage.until_phase(*id, Phase::Clean).await;
    }

    let truth = stage.world.truth();
    assert_eq!(truth.most_agents, 2);
    assert_eq!(truth.prs.len(), 5);
}

#[tokio::test(start_paused = true)]
async fn new_works_begin_in_the_order_of_the_user() {
    let mut settings = settings();
    settings.limits.agents = 0;
    let (stage, ids) = Stage::with(Plan::default(), settings.clone(), 3).await;
    stage.works.move_to(ids[2], 0).await.expect("move");
    assert_eq!(stage.works.queue(), [ids[2], ids[0], ids[1]]);
    assert_eq!(stage.world.truth().runs, []);

    settings.limits.agents = 1;
    stage.works.set_settings(settings);
    for id in &ids {
        stage.until_phase(*id, Phase::Clean).await;
    }

    let runs = stage.world.truth().runs.clone();
    let mut order: Vec<WorkId> = runs.into_iter().map(|(work, _)| work).collect();
    order.dedup();
    assert_eq!(order[0], ids[2]);
    let first = |id| order.iter().position(|other| *other == id);
    assert!(first(ids[0]) < first(ids[1]));
}

#[tokio::test(start_paused = true)]
async fn the_queue_is_the_same_after_a_restart() {
    let mut settings = settings();
    settings.limits.agents = 0;
    let (mut stage, ids) = Stage::with(Plan::default(), settings, 3).await;
    stage.works.move_to(ids[1], 9).await.expect("move");

    stage.restart().await;

    assert_eq!(stage.works.queue(), [ids[0], ids[2], ids[1]]);
}

/// The user counts only the works that they see waiting.
#[tokio::test(start_paused = true)]
async fn only_works_that_wait_have_a_place_in_the_queue() {
    let mut settings = settings();
    settings.limits.agents = 0;
    let (stage, ids) = Stage::with(Plan::default(), settings.clone(), 4).await;
    settings.limits.agents = 1;
    stage.works.set_settings(settings);
    stage.until_step(ids[0], Step::Plan).await;
    assert_eq!(stage.works.queue(), ids[1..]);

    stage.works.move_to(ids[3], 1).await.expect("move");

    assert_eq!(stage.works.queue(), [ids[1], ids[3], ids[2]]);
    let begun = stage.works.move_to(ids[0], 0).await;
    let expected = "This work doesn't wait to begin any more, so it has no place in the queue.";
    assert_eq!(begun, Err(expected.into()));
    let gone = stage.works.move_to(WorkId(Uuid::nil()), 0).await;
    assert_eq!(gone, Err("This work isn't there any more.".into()));
    assert_eq!(stage.works.queue(), [ids[1], ids[3], ids[2]]);
}

/// The made-up world panics if two are in one folder.
#[tokio::test(start_paused = true)]
async fn two_works_never_share_a_folder() {
    let (stage, ids) = Stage::with(Plan::default(), settings(), 1).await;
    stage.until_step(ids[0], Step::Build).await;
    let same = NewWork {
        repo: "Shop/Pay".into(),
        ..new_work(1)
    };

    let error = stage.works.add(same.clone()).await;

    let error = error.expect_err("the folder is in use");
    assert!(error.contains("PAY-1 already works on"), "{error}");

    // Its agent takes a moment to end, and the next work has to wait for that.
    stage.wish(ids[0], Wish::Drop).await;
    let second = stage.works.add(same).await.expect("it is free");
    stage.until_step(second, Step::Folder).await;
    {
        // As if the old folder had been removed.
        let mut truth = stage.world.truth();
        let folder = truth.folders.get_mut("feat/pay-1");
        folder.expect("the old folder").commits.clear();
    }
    stage.until_step(second, Step::Plan).await;
}

/// Or both could get the last free agent.
#[tokio::test(start_paused = true)]
async fn a_change_of_the_queue_while_a_work_starts_lets_no_other_in() {
    let mut settings = settings();
    settings.limits.agents = 0;
    let (stage, ids) = Stage::with(Plan::default(), settings.clone(), 2).await;
    stage.book.is_slow.store(true, Ordering::Relaxed);
    settings.limits.agents = 1;
    stage.works.set_settings(settings);
    sleep(SHORT / 2).await;

    stage.works.move_to(ids[1], 0).await.expect("move");

    stage.until_step(ids[0], Step::Plan).await;
    assert_eq!(stage.work(ids[1]).phase, Phase::Queued);
    for id in &ids {
        stage.until_phase(*id, Phase::Clean).await;
    }
    assert_eq!(stage.world.truth().most_agents, 1);
}

/// All works look at once otherwise, which a slow computer notices.
#[tokio::test(start_paused = true)]
async fn after_a_start_only_two_look_at_once() {
    let mut settings = settings();
    settings.limits.agents = 6;
    settings.limits.waiting_prs = 9;
    let (mut stage, ids) = Stage::with(Plan::default(), settings, 6).await;
    for id in &ids {
        stage.until_step(*id, Step::Plan).await;
    }
    stage.world.truth().most_looks = 0;

    stage.restart().await;
    // They look once more before each push, and as many at once as get there.
    let begins_again = |state: &WorkState| {
        let open = state.saved.work.step.as_ref();
        open.is_some_and(|record| record.step == Step::Plan && record.attempt == 2)
    };
    for id in &ids {
        stage.until(*id, "begun again", begins_again).await;
    }

    assert_eq!(stage.world.truth().most_looks, 2);
    for id in &ids {
        stage.until_phase(*id, Phase::Clean).await;
    }
}

/// Or it would look as if it still worked.
#[tokio::test(start_paused = true)]
async fn a_mistake_of_ours_is_told_and_the_others_go_on() {
    let (stage, ids) = Stage::with(Plan::default(), settings(), 2).await;
    stage.until_step(ids[0], Step::Test).await;
    stage.world.truth().plan.mistake = Some(ids[0]);
    let has_trouble = |state: &WorkState| state.trouble.is_some();
    stage.until(ids[0], "in trouble", has_trouble).await;

    let state = stage.state(ids[0]);
    let expected = "Something went wrong with this work. Restart cruisectl to go on.";
    assert_eq!(state.trouble.as_deref(), Some(expected));
    assert!(!state.is_busy);
    assert!(stage.works.wish(ids[0], Wish::Pause).await.is_err());
    stage.until_phase(ids[1], Phase::Clean).await;
}

#[tokio::test(start_paused = true)]
async fn of_two_at_the_same_moment_only_one_gets_the_folder() {
    let (stage, _) = Stage::with(Plan::default(), settings(), 0).await;

    let add = || stage.works.add(new_work(1));
    let (first, second) = tokio::join!(add(), add());

    assert_ne!(first.is_ok(), second.is_ok());
    assert_eq!(stage.works.states().len(), 1);
}

/// Its agent ended with it.
#[tokio::test(start_paused = true)]
async fn a_mistake_during_an_agent_frees_its_place() {
    let mut settings = settings();
    settings.limits.agents = 1;
    let (stage, ids) = Stage::with(Plan::default(), settings, 2).await;
    stage.world.truth().plan.misreads = Some(ids[0]);

    stage.until_phase(ids[1], Phase::Clean).await;

    assert!(stage.state(ids[0]).trouble.is_some());
}

/// Our mistake doesn't give them more time.
#[tokio::test(start_paused = true)]
async fn colleagues_still_have_the_pr_of_a_work_with_a_mistake() {
    let mut settings = settings();
    settings.limits.waiting_prs = 1;
    let (stage, ids) = Stage::with(Plan::default(), settings, 1).await;
    stage.until_phase(ids[0], Phase::Clean).await;
    stage.wish(ids[0], Wish::Sent).await;
    let second = stage.works.add(new_work(2)).await.expect("add");

    stage.world.truth().plan.mistake = Some(ids[0]);
    let has_trouble = |state: &WorkState| state.trouble.is_some();
    stage.until(ids[0], "in trouble", has_trouble).await;
    sleep(Duration::from_secs(60 * 60)).await;

    assert_eq!(stage.work(second).phase, Phase::Queued);
}

/// Whoever gives out the agents does it for all works.
#[tokio::test(start_paused = true)]
async fn a_mistake_while_agents_are_given_out_stops_no_work() {
    let mut settings = settings();
    settings.limits.agents = 1;
    let (stage, ids) = Stage::with(Plan::default(), settings, 2).await;
    stage.until_step(ids[0], Step::Plan).await;
    stage.world.truth().plan.has_no_program = true;
    sleep(Duration::from_secs(10 * 60)).await;
    stage.world.truth().plan.has_no_program = false;

    for id in &ids {
        stage.until_phase(*id, Phase::Clean).await;
    }
}
