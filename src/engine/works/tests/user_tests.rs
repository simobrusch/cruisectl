//! What the user wants, also while something runs.

use super::*;

#[tokio::test(start_paused = true)]
async fn a_paused_work_stays_paused() {
    let (mut stage, ids) = Stage::with(Plan::default(), settings(), 1).await;
    let id = ids[0];
    stage.until_step(id, Step::Build).await;
    stage.wish(id, Wish::Pause).await;
    stage.until(id, "quiet", |state| !state.is_busy).await;
    let runs = stage.world.truth().runs.clone();

    for _ in 0..2 {
        sleep(Duration::from_secs(60 * 60)).await;
        assert_eq!(stage.work(id).hold, Some(Hold::Paused));
        assert_eq!(stage.world.truth().runs, runs);
        assert_eq!(stage.world.truth().agents, 0);
        stage.restart().await;
    }

    stage.wish(id, Wish::Go).await;
    stage.until_phase(id, Phase::Clean).await;
}

/// The agent may still write its last file.
#[tokio::test(start_paused = true)]
async fn go_right_after_a_pause_waits_for_the_end_of_the_step() {
    let (stage, ids) = Stage::with(Plan::default(), settings(), 1).await;
    stage.until_step(ids[0], Step::Build).await;

    stage.wish(ids[0], Wish::Pause).await;
    stage.wish(ids[0], Wish::Go).await;

    stage.until_phase(ids[0], Phase::Clean).await;
    let files = stage.world.truth().folders["feat/pay-1"].files.clone();
    assert_eq!(files, "start+form");
    assert_eq!(stage.work(ids[0]).counts.failed, 0);
}

#[tokio::test(start_paused = true)]
async fn the_folder_is_only_free_for_the_user_when_nothing_runs() {
    let plan = Plan {
        is_endless: true,
        ..Plan::default()
    };
    let (stage, ids) = Stage::with(plan, settings(), 1).await;
    let id = ids[0];
    stage.until_step(id, Step::Readiness).await;
    assert!(stage.state(id).is_busy);

    stage.wish(id, Wish::TakeOver).await;
    stage.until(id, "quiet", |state| !state.is_busy).await;

    assert_eq!(stage.work(id).hold, Some(Hold::TakenOver));
    let _user = stage.world.enter("feat/pay-1");
    sleep(Duration::from_secs(60 * 60)).await;
    assert_eq!(stage.world.truth().agents, 0);
}

/// Time passes for it meanwhile, which starts and ends nothing.
#[tokio::test(start_paused = true)]
async fn a_long_step_stays_busy_until_its_end() {
    let (stage, ids) = Stage::with(Plan::default(), settings(), 1).await;
    stage.until_step(ids[0], Step::Plan).await;

    sleep(LONG.mul_f32(0.9)).await;

    let state = stage.state(ids[0]);
    assert!(state.is_busy);
    assert_eq!(state.saved.work.phase, Phase::Doing(Step::Plan));
    assert_eq!(stage.world.truth().agents, 1);
}

#[tokio::test(start_paused = true)]
async fn a_dropped_work_ends_its_step_and_begins_nothing() {
    let (stage, ids) = Stage::with(Plan::default(), settings(), 1).await;
    stage.until_step(ids[0], Step::Build).await;

    stage.wish(ids[0], Wish::Drop).await;
    let is_over = |state: &WorkState| state.saved.work.step.is_none() && !state.is_busy;
    stage.until(ids[0], "over", is_over).await;
    sleep(Duration::from_secs(60 * 60)).await;

    assert_eq!(stage.work(ids[0]).phase, Phase::Dropped);
    assert_eq!(stage.world.truth().deeds, Vec::<String>::new());
    // The check, the plan and the build.
    assert_eq!(stage.world.truth().runs.len(), 3);
}

#[tokio::test(start_paused = true)]
async fn an_order_to_a_clean_work_begins_the_next_round() {
    let plan = Plan::default();
    let (stage, ids) = Stage::with(plan, settings(), 1).await;
    stage.until_phase(ids[0], Phase::Clean).await;

    stage
        .wish(ids[0], Wish::SendBack("Also for Visa".into()))
        .await;

    stage.until_step(ids[0], Step::Fix).await;
    stage.until_phase(ids[0], Phase::Clean).await;
    let remote = stage.world.truth().remote["feat/pay-1"].clone();
    assert_eq!(remote.files, "start+form+fix");
}

/// Nothing runs there now, but it isn't known yet what the last step did.
#[tokio::test(start_paused = true)]
async fn a_folder_is_not_free_before_the_last_step_is_clear() {
    let (mut stage, ids) = Stage::with(Plan::default(), settings(), 1).await;
    stage.until_step(ids[0], Step::Build).await;
    stage.world.truth().plan.is_loud = true;
    stage.restart().await;
    let is_waiting = |state: &WorkState| state.saved.work.wait.is_some() && !state.is_busy;
    stage.until(ids[0], "waiting", is_waiting).await;

    stage.wish(ids[0], Wish::TakeOver).await;

    assert!(stage.state(ids[0]).is_busy);
    stage.until(ids[0], "quiet", |state| !state.is_busy).await;
}

/// The words of the user would be gone without anybody saying so.
#[tokio::test(start_paused = true)]
async fn a_wish_that_changes_nothing_is_an_error() {
    let (stage, ids) = Stage::with(Plan::default(), settings(), 1).await;
    stage.until_step(ids[0], Step::Build).await;
    let before = stage.saved(ids[0]);

    let wish = Wish::SendBack("Also for Visa".into());
    let error = stage.works.wish(ids[0], wish).await;

    let expected = "That isn't possible at this point, so nothing was changed. \
        Look at the work again.";
    assert_eq!(error, Err(expected.into()));
    assert_eq!(stage.saved(ids[0]), before);
}

/// The work itself is still there.
#[tokio::test(start_paused = true)]
async fn a_wish_that_nobody_hears_says_why() {
    let (stage, ids) = Stage::with(Plan::default(), settings(), 2).await;
    stage.world.truth().plan.mistake = Some(ids[0]);
    let has_trouble = |state: &WorkState| state.trouble.is_some();
    stage.until(ids[0], "in trouble", has_trouble).await;

    let error = stage.works.wish(ids[0], Wish::Pause).await;
    let expected = "Something went wrong with this work. Restart cruisectl to go on.";
    assert_eq!(error, Err(expected.into()));

    stage.works.close().await;
    let error = stage.works.wish(ids[1], Wish::Pause).await;
    let expected = "cruisectl is ending, so nothing was changed. Try again after the next start.";
    assert_eq!(error, Err(expected.into()));

    let nobody = WorkId(Uuid::nil());
    let error = stage.works.wish(nobody, Wish::Pause).await;
    assert_eq!(error, Err("This work isn't there any more.".into()));
}

/// Each commit is inspected anew, and the change is still in it.
#[tokio::test(start_paused = true)]
async fn an_accepted_check_is_not_asked_about_again() {
    let plan = Plan {
        weakened: Some("w1".into()),
        needs_fix: true,
        ..Plan::default()
    };
    let (mut stage, ids) = Stage::with(plan, settings(), 1).await;
    let id = ids[0];
    let checks = vec![WeakId("w1".into())];
    let held = |state: &WorkState| state.saved.work.hold.is_some();
    stage.until(id, "held", held).await;
    assert_eq!(stage.work(id).hold, Some(Hold::Weakened(checks.clone())));

    let accepted = stage.works.accept(id, checks, "It was a bad test.").await;

    assert_eq!(accepted, Ok(()));
    // It counts after a new start too.
    stage.restart().await;
    stage.until_phase(id, Phase::Clean).await;
    assert_eq!(
        stage.world.truth().remote["feat/pay-1"].files,
        "start+form+fix"
    );
}

fn weak(id: &str, reason: Option<(&str, Timestamp)>) -> SeenChange {
    SeenChange {
        change: weak_change(id),
        agreed: reason.map(|(reason, at)| Agreed {
            reason: reason.into(),
            at,
        }),
    }
}

/// So that they can judge it, and that others can read later why it is fine.
#[tokio::test(start_paused = true)]
async fn a_weakened_check_is_saved_with_its_text_and_the_reason() {
    let plan = Plan {
        weakened: Some("w1".into()),
        needs_fix: true,
        ..Plan::default()
    };
    let (mut stage, ids) = Stage::with(plan, settings(), 1).await;
    let id = ids[0];
    stage.until_held(id).await;
    assert_eq!(
        stage.saved(id).beside.weakened,
        Some(vec![weak("w1", None)])
    );
    assert!(stage.world.truth().remote.is_empty(), "it is pushed unseen");

    let checks = vec![WeakId("w1".into())];
    let at = stage.world.time();
    let accepted = stage.works.accept(id, checks, "It was a bad test.").await;
    assert_eq!(accepted, Ok(()));

    let agreed = [weak("w1", Some(("It was a bad test.", at)))];
    assert_eq!(stage.saved(id).beside.weakened, Some(agreed.to_vec()));
    // The fix after it is inspected anew.
    stage.restart().await;
    stage.until_phase(id, Phase::Clean).await;
    assert_eq!(stage.saved(id).beside.weakened, Some(agreed.to_vec()));
}

#[tokio::test(start_paused = true)]
async fn another_change_needs_another_reason() {
    let plan = Plan {
        weakened: Some("w1".into()),
        needs_fix: true,
        ..Plan::default()
    };
    let (stage, ids) = Stage::with(plan, settings(), 1).await;
    let id = ids[0];
    stage.until_held(id).await;
    let checks = vec![WeakId("w1".into())];
    let accepted = stage.works.accept(id, checks, "It was a bad test.").await;
    assert_eq!(accepted, Ok(()));
    stage.world.truth().plan.weakened = Some("w2".into());

    let hold = stage.until_held(id).await;

    assert_eq!(hold, Hold::Weakened(vec![WeakId("w2".into())]));
    // The first one isn't in the files any more.
    assert_eq!(
        stage.saved(id).beside.weakened,
        Some(vec![weak("w2", None)])
    );
}

/// The agent gets to know what to undo, and afterwards nothing is left of it.
#[tokio::test(start_paused = true)]
async fn a_change_that_is_undone_is_gone_after_the_next_look() {
    let plan = Plan {
        weakened: Some("w1".into()),
        ..Plan::default()
    };
    let (stage, ids) = Stage::with(plan, settings(), 1).await;
    let id = ids[0];
    stage.until_held(id).await;

    stage.wish(id, Wish::Undo).await;
    stage.until_step(id, Step::Build).await;
    assert_eq!(
        stage.saved(id).beside.weakened,
        Some(vec![weak("w1", None)])
    );
    assert_eq!(stage.work(id).round, 0);
    {
        let mut truth = stage.world.truth();
        truth.plan.weakened = None;
        // The agent has to change something.
        let folder = truth.folders.get_mut("feat/pay-1").expect("a folder");
        folder.files.push_str("+undone");
    }

    stage.until_phase(id, Phase::Clean).await;
    assert_eq!(stage.saved(id).beside.weakened, Some(Vec::new()));
}

/// The reason is all that others learn about it later.
#[tokio::test(start_paused = true)]
async fn accepting_needs_a_reason() {
    let plan = Plan {
        weakened: Some("w1".into()),
        ..Plan::default()
    };
    let (stage, ids) = Stage::with(plan, settings(), 1).await;
    let id = ids[0];
    let hold = stage.until_held(id).await;
    let checks = || vec![WeakId("w1".into())];
    for reason in ["", "  \n", "\u{202e}\t"] {
        let refused = stage.works.accept(id, checks(), reason).await;
        let why = "Write why this is fine. Nothing was changed.";
        assert_eq!(refused, Err(why.into()), "{reason:?}");
    }
    assert_eq!(stage.work(id).hold, Some(hold));
    assert_eq!(stage.works.accept(id, checks(), "x").await, Ok(()));
}

/// Its pull request then says nothing about them, as if there were none.
#[tokio::test(start_paused = true)]
async fn a_list_that_got_lost_is_made_anew_before_others_read_about_it() {
    for sql in [
        "UPDATE works SET beside = json_set(beside, '$.weakened[0].change', 7)",
        "UPDATE works SET beside = json_remove(beside, '$.weakened')",
    ] {
        let plan = Plan {
            weakened: Some("w1".into()),
            ..Plan::default()
        };
        let (mut stage, ids) = Stage::with(plan, settings(), 1).await;
        let id = ids[0];
        stage.until_held(id).await;
        let checks = vec![WeakId("w1".into())];
        let accepted = stage.works.accept(id, checks, "It was a bad test.").await;
        assert_eq!(accepted, Ok(()));
        stage.until_step(id, Step::Open).await;
        stage.kill();
        stage.damage(sql);
        stage.works.start().await.expect("start");
        assert_eq!(stage.saved(id).beside.weakened, None);

        stage.until_phase(id, Phase::Clean).await;

        let part = stage.world.truth().prs[0].part.clone().expect("a text");
        assert!(part.contains("It was a bad test."), "{part}");
    }
}

/// A version before saved only their IDs, and nobody can judge these.
#[tokio::test(start_paused = true)]
async fn without_the_texts_nobody_is_asked() {
    let plan = Plan {
        weakened: Some("w1".into()),
        ..Plan::default()
    };
    let (mut stage, ids) = Stage::with(plan, settings(), 1).await;
    let id = ids[0];
    stage.until_held(id).await;
    stage.kill();
    stage.damage("UPDATE works SET beside = json_remove(beside, '$.weakened')");
    // Something else is weakened by now.
    stage.world.truth().plan.weakened = Some("w2".into());
    stage.start().await;
    stage.until_step(id, Step::Inspect).await;

    let hold = stage.until_held(id).await;

    assert_eq!(hold, Hold::Weakened(vec![WeakId("w2".into())]));
    let weakened = stage.saved(id).beside.weakened;
    assert_eq!(weakened, Some(vec![weak("w2", None)]));
    assert!(stage.world.truth().remote.is_empty(), "it is pushed unseen");
}
