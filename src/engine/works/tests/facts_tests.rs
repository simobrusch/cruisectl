//! What GitHub says about the pull request of a real work, and what is missing.

use super::review_tests::{finds_nothing, office_in};
use super::*;
use crate::domain::Gap;

async fn clean() -> (Stage, WorkId) {
    let plan = Plan {
        message: Some("PAY-1 Pay by card".into()),
        ..Plan::default()
    };
    let (stage, id) = office_in(plan, [finds_nothing()]).await;
    stage.until_phase(id, Phase::Clean).await;
    (stage, id)
}

async fn facts(stage: &Stage, saved: &SavedWork) -> Facts {
    stage.words().facts(&*stage.world, saved).await
}

#[tokio::test(start_paused = true)]
async fn a_work_hears_what_github_shows() {
    let (stage, id) = clean().await;
    let saved = stage.saved(id);

    let known = facts(&stage, &saved).await;

    let truth = stage.world.truth();
    assert_eq!(known.evidence, truth.evidence("feat/pay-1"));
    assert_eq!(known.title, truth.prs[0].title);
    assert_eq!(
        (known.pr, known.findings),
        (PrState::Draft, Some(Vec::new()))
    );
}

#[tokio::test(start_paused = true)]
async fn the_state_of_the_pull_request_is_the_one_on_github() {
    let (stage, id) = clean().await;
    let saved = stage.saved(id);

    stage.world.truth().plan.is_sent = true;
    assert_eq!(facts(&stage, &saved).await.pr, PrState::Ready);
    for (state, expected) in [
        (State::Merged(fixtures::at(5)), PrState::Merged),
        (State::Closed(fixtures::at(5)), PrState::Closed),
    ] {
        stage.world.truth().prs[0].state = state;
        assert_eq!(facts(&stage, &saved).await.pr, expected);
    }
}

/// Not "no checks", and not another state than the one we know.
#[tokio::test(start_paused = true)]
async fn what_nobody_could_read_is_a_gap() {
    let (stage, id) = clean().await;
    for is_ready in [false, true] {
        for change in [
            |plan: &mut Plan| plan.is_offline = true,
            |plan: &mut Plan| plan.hides_prs = true,
            |plan: &mut Plan| {
                plan.bad_read = Some(PortError::Login {
                    problem: LoginProblem::Rejected,
                    text: "No.".into(),
                });
            },
        ] {
            let mut saved = stage.saved(id);
            saved.work.is_ready = is_ready;
            let before = stage.world.truth().plan.clone();
            change(&mut stage.world.truth().plan);

            let known = facts(&stage, &saved).await;

            stage.world.truth().plan = before;
            let gap = Gap::SourceFailed("the pull request".into());
            assert_eq!(known.evidence.gaps, [gap]);
            assert_eq!(known.evidence.runs, None);
            assert_eq!(Some(known.evidence.head), saved.work.pushed);
            let expected = if is_ready {
                PrState::Ready
            } else {
                PrState::Draft
            };
            assert_eq!(known.pr, expected);
            assert_eq!(known.findings, Some(Vec::new()), "these are ours");
        }
    }
}

#[tokio::test(start_paused = true)]
async fn the_time_since_the_push_is_the_one_of_this_commit() {
    let (stage, id) = clean().await;
    let saved = stage.saved(id);
    let steps = stage.steps(id).into_iter();
    let mut pushed = steps.filter_map(|line| match line.part {
        StepPart::Ended {
            result: StepResult::Said(StepEnd::Done(Yield::Pushed(_))),
            at,
            ..
        } => Some(at),
        _ => None,
    });
    let pushed = pushed.next_back().expect("a push");
    sleep(Duration::from_secs(60 * 60)).await;

    let known = facts(&stage, &saved).await;

    let passed = stage.world.time().duration_since(pushed);
    assert!(known.since_push > SignedDuration::from_mins(60));
    assert!((passed - known.since_push).abs() < SignedDuration::from_secs(10));

    // Then checks can still start, for all that anybody knows.
    let mut other = saved;
    other.work.pushed = Some(Sha("newer".into()));
    assert_eq!(facts(&stage, &other).await.since_push, SignedDuration::ZERO);
}

/// It takes one request for each run, and nobody needs it before all checks have ended.
#[tokio::test(start_paused = true)]
async fn first_errors_are_only_read_when_somebody_needs_them() {
    let (stage, id) = clean().await;
    stage.world.truth().plan.title_check = Some(TitleCheck {
        name: "main",
        wants: "never",
        is_for_edits: true,
    });
    stage.world.truth().rename("Mine");
    let clean = stage.saved(id);
    facts(&stage, &clean).await;
    assert_eq!(stage.world.truth().looked, [], "the work rests");

    let mut checking = clean;
    checking.work.phase = Phase::Checking;
    facts(&stage, &checking).await;
    assert_eq!(stage.world.truth().looked.len(), 1);

    let mut held = checking.clone();
    held.work.hold = Some(Hold::Paused);
    facts(&stage, &held).await;
    let mut older = checking.clone();
    older.work.pushed = Some(Sha("older".into()));
    facts(&stage, &older).await;
    stage.world.truth().plan.still_runs = true;
    facts(&stage, &checking).await;
    assert_eq!(stage.world.truth().looked.len(), 1);
}

/// Each one takes several requests, and this is asked again and again.
#[tokio::test(start_paused = true)]
async fn only_a_few_first_errors_are_read_at_once() {
    let (stage, id) = clean().await;
    stage.world.truth().plan.others_fail = 9;
    let mut saved = stage.saved(id);
    saved.work.phase = Phase::Checking;

    let known = facts(&stage, &saved).await;

    assert_eq!(known.evidence.checks.len(), 11, "all of them are known");
    assert_eq!(stage.world.truth().looked.len(), 5);
}

/// It would be a question at once, though GitHub only had no answer for a moment.
#[tokio::test(start_paused = true)]
async fn a_new_title_that_nobody_can_write_yet_is_a_gap() {
    let (stage, id) = clean().await;
    {
        let mut truth = stage.world.truth();
        truth.plan.title_check = Some(TitleCheck {
            name: "PR title",
            wants: "never",
            is_for_edits: true,
        });
        truth.rename("PAY-1 Pay by card");
        truth.plan.loses_repo = true;
    }
    let mut saved = stage.saved(id);
    saved.work.phase = Phase::Checking;

    let known = facts(&stage, &saved).await;

    let gap = Gap::SourceFailed("what a new title needs".into());
    assert_eq!((known.evidence.gaps, known.can_retitle), (vec![gap], false));

    // Nobody needs one after the only try.
    saved.work.counts.is_retitled = true;
    assert_eq!(facts(&stage, &saved).await.evidence.gaps, []);
}
