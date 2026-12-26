//! A work acts for one login of GitHub, and asks if that isn't there.

use super::draft_tests::{says, usual, with_message};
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

/// Git would push with whatever login it has.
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

/// Lets the user log in as somebody else.
fn log_in_as(stage: &Stage, me: &str) {
    let mut truth = stage.world.truth();
    truth.plan.me = Some(me.into());
    truth.plan.has_other_login = false;
}

/// The answer to the question that the work asks now.
fn go_as(stage: &Stage, id: WorkId, me: &str) -> Wish {
    Wish::GoAs {
        me: me.into(),
        seen: stage.work(id).since,
    }
}

#[tokio::test(start_paused = true)]
async fn a_work_can_go_on_as_who_is_logged_in_now() {
    let now = "as somebody else now";
    let before_push = "as alex now, and somebody else started this";
    for (step, reason) in [
        (Step::Push, before_push),
        (Step::Open, now),
        (Step::AskCopilot, now),
        (Step::Describe, now),
    ] {
        let (mut stage, ids) = Stage::with(Plan::default(), settings(), 1).await;
        stage.until_phase(ids[0], Phase::Doing(step)).await;
        stage.world.truth().plan.has_other_login = true;
        assert_asked(&stage, ids[0], reason).await;
        log_in_as(&stage, "b2");

        let wish = go_as(&stage, ids[0], "b2");
        stage.wish(ids[0], wish).await;

        let beside = stage.saved(ids[0]).beside;
        assert_eq!(beside.me.as_deref(), Some("b2"));
        assert_eq!(beside.earlier, [ME]);
        stage.restart().await;
        stage.until_phase(ids[0], Phase::Clean).await;
        let deeds = stage.world.truth().deeds.clone();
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

/// Or the work would open it again and again, and GitHub would refuse it.
#[tokio::test(start_paused = true)]
async fn what_the_login_before_has_sent_is_found_first() {
    let plan = Plan {
        loses_answer: true,
        ..Plan::default()
    };
    let (stage, ids) = Stage::with(plan, settings(), 1).await;
    let mut changed = stage.works.changed();
    while stage.world.truth().prs.is_empty() {
        changed.changed().await.expect("an engine");
    }
    stage.world.truth().plan.has_other_login = true;
    assert_asked(&stage, ids[0], "as somebody else now").await;
    log_in_as(&stage, "b2");

    let wish = go_as(&stage, ids[0], "b2");
    stage.wish(ids[0], wish).await;

    stage.until_phase(ids[0], Phase::Clean).await;
    let truth = stage.world.truth();
    assert_eq!(truth.prs.len(), 1);
    assert_eq!(truth.prs[0].by, ME);
    let opened = truth.deeds.iter().filter(|deed| *deed == "Open");
    assert_eq!(opened.count(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_work_that_lost_its_login_can_go_on_with_one() {
    let stage = Stage::new(Plan::default(), settings());
    stage.start().await;
    let new = NewWork {
        beside: Beside::default(),
        ..new_work(1)
    };
    let id = stage.works.add(new).await.expect("add");
    stage.until_phase(id, Phase::Doing(Step::Push)).await;
    assert_asked(&stage, id, "nobody knows which GitHub login it began with").await;

    stage.wish(id, go_as(&stage, id, ME)).await;

    stage.until_phase(id, Phase::Clean).await;
    assert_eq!(stage.saved(id).beside.earlier, Vec::<String>::new());
}

/// Whoever says yes to this has read a question about GitHub, and no other one.
#[tokio::test(start_paused = true)]
async fn another_question_is_no_place_to_change_the_login() {
    let rules = LoopRules {
        ask_before_push: true,
        ..settings().rules
    };
    let settings = Settings {
        rules,
        ..settings()
    };
    let (stage, ids) = Stage::with(Plan::default(), settings, 1).await;
    assert_eq!(stage.until_held(ids[0]).await, Hold::AskPush);
    let before = stage.saved(ids[0]);

    let wish = go_as(&stage, ids[0], "b2");
    let result = stage.works.wish(ids[0], wish).await;

    assert_eq!(result, Err(super::super::drive::NOTHING_CHANGED.into()));
    assert_eq!(stage.saved(ids[0]), before);
}

/// The user has read another one than the work asks by now.
#[tokio::test(start_paused = true)]
async fn an_answer_to_an_earlier_question_changes_no_login() {
    let (stage, ids) = Stage::with(Plan::default(), settings(), 1).await;
    stage.until_phase(ids[0], Phase::Doing(Step::Open)).await;
    stage.world.truth().plan.has_other_login = true;
    assert_asked(&stage, ids[0], "as somebody else now").await;
    let late = go_as(&stage, ids[0], "b2");
    stage.wish(ids[0], Wish::Go).await;
    assert_asked(&stage, ids[0], "as somebody else now").await;
    let before = stage.saved(ids[0]);

    let result = stage.works.wish(ids[0], late).await;

    assert_eq!(result, Err(super::super::drive::NOTHING_CHANGED.into()));
    assert_eq!(stage.saved(ids[0]), before);
}
