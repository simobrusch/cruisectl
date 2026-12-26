//! A work acts for one login of GitHub, and asks if that isn't there.

use super::draft_tests::{says, usual, with_message};
use super::*;

/// Asked soon, and with the reason.
async fn assert_asked(stage: &Stage, id: WorkId, reason: &str) {
    let began = Instant::now();
    let hold = stage.until_held(id).await;
    let text = hold.to_string();
    assert!(text.contains(reason), "{text}");
    let passed = began.elapsed();
    assert!(passed < Duration::from_secs(2 * 60), "after {passed:?}");
}

/// Git would push with whatever login it has. No answer of the user could tell which one was
/// meant, so the question says what helps.
#[tokio::test(start_paused = true)]
async fn without_a_login_nothing_is_pushed() {
    let stage = Stage::new(Plan::default(), settings());
    stage.start().await;
    let new = NewWork {
        beside: Beside::default(),
        ..new_work(1)
    };
    let id = stage.works.add(new).await.expect("add");
    stage.until_phase(id, Phase::Doing(Step::Push)).await;

    let reason =
        "nobody knows which GitHub login it began with. Drop it and hand the story over again";
    assert_asked(&stage, id, reason).await;

    assert_eq!(stage.world.truth().deeds, Vec::<String>::new());
}

/// Jira can take a while to answer before a push.
#[tokio::test(start_paused = true)]
async fn a_login_that_changes_right_before_a_push_is_noticed() {
    let team = Team::new([Turn::plans(), says(&usual())]);
    let plan = with_message("PAY-1 Pay by card");
    let stage = Stage::with_team(plan, settings(), Some(team.clone()));
    stage.start().await;
    let id = stage.works.add(new_work(1)).await.expect("add");
    stage.until_step(id, Step::Commit).await;
    team.is_silent.store(true, Ordering::Relaxed);
    stage.until_step(id, Step::Push).await;
    sleep(SHORT * 5).await;
    stage.world.truth().plan.has_other_login = true;

    assert_asked(&stage, id, "as alex now, and somebody else started this").await;

    assert_eq!(stage.world.truth().deeds, Vec::<String>::new());
}

#[tokio::test(start_paused = true)]
async fn another_login_is_a_question_at_once_and_then_it_goes_on() {
    for step in [Step::Open, Step::AskCopilot, Step::Describe] {
        let (stage, ids) = Stage::with(Plan::default(), settings(), 1).await;
        stage.until_phase(ids[0], Phase::Doing(step)).await;
        stage.world.truth().plan.has_other_login = true;

        assert_asked(&stage, ids[0], "as somebody else now").await;

        stage.world.truth().plan.has_other_login = false;
        stage.wish(ids[0], Wish::Go).await;
        stage.until_phase(ids[0], Phase::Clean).await;
        let deeds = stage.world.truth().deeds.clone();
        // The last text says that it is clean.
        let expected = [
            "push start+form",
            "Open",
            "AskCopilot",
            "Describe",
            "Describe",
        ];
        assert_eq!(deeds, expected, "{step:?}");
    }
}

/// It may have been sent before, and only its own login can find that out.
#[tokio::test(start_paused = true)]
async fn a_paused_step_asks_for_its_login_too() {
    let (stage, ids) = Stage::with(Plan::default(), settings(), 1).await;
    stage.until_step(ids[0], Step::Open).await;
    stage.wish(ids[0], Wish::Pause).await;
    stage.until(ids[0], "quiet", |state| !state.is_busy).await;
    stage.world.truth().plan.has_other_login = true;

    stage.wish(ids[0], Wish::Go).await;

    assert_asked(&stage, ids[0], "as somebody else now").await;
}
