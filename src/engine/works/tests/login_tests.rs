//! A work acts for one login of GitHub, and asks if that isn't there.

use super::*;
use crate::ports::LoginProblem;

/// Asked soon, and with the reason.
async fn assert_asked(stage: &Stage, id: WorkId, reason: &str) {
    let began = Instant::now();
    let hold = stage.until_held(id).await;
    let text = hold.to_string();
    assert!(text.contains(reason), "{text}");
    let passed = began.elapsed();
    assert!(passed < Duration::from_secs(2 * 60), "after {passed:?}");
}

#[tokio::test(start_paused = true)]
async fn without_a_login_nothing_is_sent_to_github() {
    let stage = Stage::new(Plan::default(), settings());
    stage.start().await;
    let new = NewWork {
        beside: Beside::default(),
        ..new_work(1)
    };
    let id = stage.works.add(new).await.expect("add");
    stage.until_phase(id, Phase::Doing(Step::Open)).await;

    assert_asked(&stage, id, "nobody was logged in to GitHub").await;

    assert_eq!(stage.world.truth().prs, []);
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

/// The pull request was found, and then it couldn't be read any more.
#[tokio::test(start_paused = true)]
async fn a_login_that_ends_before_the_pr_is_read_is_a_question() {
    let (stage, ids) = Stage::with(Plan::default(), settings(), 1).await;
    stage.until_step(ids[0], Step::Open).await;
    {
        let mut truth = stage.world.truth();
        truth.plan.loses_answer = true;
        truth.plan.bad_read = Some(PortError::Login {
            problem: LoginProblem::Rejected,
            text: "GitHub doesn't accept your login any more.".into(),
        });
    }

    assert_asked(&stage, ids[0], "doesn't accept your login").await;

    stage.wish(ids[0], Wish::Go).await;
    stage.until_phase(ids[0], Phase::Clean).await;
    assert_eq!(stage.world.truth().prs.len(), 1);
}
