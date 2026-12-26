//! Texts whose answer got lost, beside people who write in the same description.

use super::draft_tests::{is_noted, told};
use super::*;

const MINE: &str = "Mine now.";

/// Stops the engine after an update has arrived and before anybody knows it, while `change`
/// happens to the description. That also gets our part from before.
async fn after_a_lost_update(change: impl Fn(&mut FakePr, Option<String>)) -> (Stage, WorkId) {
    let plan = Plan {
        has_editors: true,
        ..Plan::default()
    };
    let (mut stage, ids) = Stage::with(plan, settings(), 1).await;
    stage.until_step(ids[0], Step::Describe).await;
    stage.world.truth().plan.loses_answer = true;
    let old = stage.world.truth().prs[0].part.clone();
    while stage.world.truth().prs[0].part == old {
        sleep(SHORT / 10).await;
    }
    {
        let mut truth = stage.world.truth();
        change(&mut truth.prs[0], old);
        truth.prs[0].is_edited = true;
    }
    stage.restart().await;
    (stage, ids[0])
}

/// Nobody can say any more whether it arrived, and waiting doesn't help.
#[tokio::test(start_paused = true)]
async fn a_change_while_the_answer_is_lost_does_not_stop_the_work() {
    for mine in [Some(MINE.to_string()), None] {
        let (stage, id) = after_a_lost_update(|pr, _| pr.part.clone_from(&mine)).await;
        let began = Instant::now();

        stage.until_phase(id, Phase::Clean).await;

        assert_eq!(stage.world.truth().prs[0].part, mine);
        let told = told(&stage, id);
        assert!(
            is_noted(&told[0], "somebody seems to have changed it"),
            "{told:?}"
        );
        assert!(began.elapsed() < Duration::from_secs(20 * 60));
    }
}

/// Two boxes that somebody ticks look the same as our text and its end. The user hears of it,
/// and the text after that is about everything anyway.
#[tokio::test(start_paused = true)]
async fn an_edit_far_from_our_part_does_not_make_it_stay_old() {
    let (stage, id) = after_a_lost_update(|pr, old| pr.part = old).await;
    let old = stage.world.truth().prs[0].part.clone();
    assert!(old.is_some());

    stage.until_phase(id, Phase::Clean).await;

    let told = told(&stage, id);
    assert!(
        is_noted(&told[0], "somebody seems to have changed it"),
        "{told:?}"
    );
    assert_eq!(told[1..], [Yield::Nothing]);
    assert_ne!(stage.world.truth().prs[0].part, old);
}

/// Nobody can have undone what never went out.
#[tokio::test(start_paused = true)]
async fn a_text_that_never_went_out_is_sent_whatever_others_have_changed() {
    let plan = Plan {
        has_editors: true,
        ..Plan::default()
    };
    let (mut stage, ids) = Stage::with(plan, settings(), 1).await;
    stage.until_step(ids[0], Step::Describe).await;
    let old = stage.world.truth().prs[0].part.clone();
    stage.world.truth().plan.is_offline = true;
    sleep(Duration::from_secs(10 * 60)).await;
    assert!(stage.work(ids[0]).hold.is_none(), "it only waits");
    stage.world.truth().prs[0].is_edited = true;
    stage.restart().await;
    stage.world.truth().plan.is_offline = false;

    stage.until_phase(ids[0], Phase::Clean).await;

    let told = told(&stage, ids[0]);
    assert_eq!(told, [Yield::Nothing, Yield::Nothing]);
    assert_ne!(stage.world.truth().prs[0].part, old);
}

/// Without a part of ours, an edit would look as if somebody had taken it out.
#[tokio::test(start_paused = true)]
async fn a_first_text_that_never_went_out_is_sent_too() {
    let plan = Plan {
        has_editors: true,
        ..Plan::default()
    };
    let (stage, ids) = Stage::with(plan, settings(), 1).await;
    stage.world.truth().prs.push(FakePr {
        id: fixtures::pr_id(9),
        by: ME.into(),
        branch: "feat/pay-1".into(),
        title: "My own".into(),
        body: String::new(),
        state: State::Open,
        part: None,
        asked: Vec::new(),
        is_edited: false,
    });
    stage.until_step(ids[0], Step::Describe).await;
    stage.world.truth().plan.is_offline = true;
    sleep(Duration::from_secs(10 * 60)).await;
    assert_eq!(stage.world.truth().prs[0].part, None);
    {
        let mut truth = stage.world.truth();
        truth.prs[0].is_edited = true;
        truth.plan.is_offline = false;
    }

    stage.until_phase(ids[0], Phase::Clean).await;

    assert!(stage.world.truth().prs[0].part.is_some());
}

/// Opening one isn't a change, so a single one can have taken our part out.
#[tokio::test(start_paused = true)]
async fn a_part_that_was_taken_out_right_after_the_opening_does_not_come_back() {
    for has_no_time in [false, true] {
        let plan = Plan {
            has_editors: true,
            has_no_time,
            loses_answer: true,
            ..Plan::default()
        };
        let (mut stage, ids) = Stage::with(plan, settings(), 1).await;
        stage.until_step(ids[0], Step::Open).await;
        while stage.world.truth().prs.is_empty() {
            sleep(SHORT / 10).await;
        }
        {
            let pr = &mut stage.world.truth().prs[0];
            pr.part = None;
            pr.is_edited = true;
        }
        stage.restart().await;

        stage.until_phase(ids[0], Phase::Clean).await;

        let truth = stage.world.truth();
        assert_eq!(truth.prs.len(), 1);
        assert_eq!(truth.prs[0].part, None, "without a time: {has_no_time}");
    }
}

/// After a crash, nobody would know what to look for, and it could be sent twice.
#[tokio::test(start_paused = true)]
async fn a_text_that_can_not_be_saved_is_not_sent() {
    let (stage, ids) = Stage::with(Plan::default(), settings(), 1).await;
    stage.book.is_without_texts.store(true, Ordering::Relaxed);

    let hold = stage.until_held(ids[0]).await;

    let is_open =
        |need| matches!(need, Hold::Needs(Need::StepFailed { step, .. }) if step == Step::Open);
    assert!(is_open(hold));
    assert_eq!(stage.world.truth().prs, []);
    stage.book.is_without_texts.store(false, Ordering::Relaxed);
    stage.wish(ids[0], Wish::Go).await;
    stage.until_phase(ids[0], Phase::Clean).await;
    assert_eq!(stage.world.truth().prs.len(), 1);
}

/// A commit can do without what GitHub says about the repo.
#[tokio::test(start_paused = true)]
async fn a_commit_does_not_wait_long_for_github() {
    let (team, plan) = (
        Team::new([Turn::plans(), Turn::builds("+form")]),
        super::draft_tests::with_message("Change by an agent"),
    );
    let stage = Stage::with_team(plan, settings(), Some(team));
    stage.start().await;
    let id = stage.works.add(new_work(1)).await.expect("add");
    stage.until_step(id, Step::Commit).await;
    stage.world.truth().plan.is_silent_about_repo = true;
    let began = Instant::now();

    stage.until_phase(id, Phase::Doing(Step::Inspect)).await;

    let took = began.elapsed();
    assert!(took < Duration::from_secs(60), "{took:?}");
}
