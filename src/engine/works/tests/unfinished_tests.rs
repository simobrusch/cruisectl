//! Files that an agent has left half done are never taken for finished ones, also if
//! nothing is left to do about the pull request.

use serde_json::json;

use super::fix_tests::*;
use super::review_tests::*;
use super::*;

/// It has changed files when it ends like this.
fn half(end: Turn) -> Turn {
    Turn {
        adds: "+half",
        ..end
    }
}

fn stalls() -> Turn {
    half(Turn::ends(StepEnd::Stalled))
}

fn gives_up() -> Turn {
    half(Turn::answers(
        json!({ "cannot": "A service is down", "answers": [] }),
    ))
}

fn pushed(stage: &Stage) -> String {
    stage.world.truth().remote["feat/pay-1"].files.clone()
}

/// The check fails, the agent ends in this way, and meanwhile the check has passed.
async fn after(first: Turn, then: impl IntoIterator<Item = Turn>) -> (Stage, WorkId) {
    let turns = [finds_nothing(), first].into_iter().chain(then);
    let (stage, id) = office_in(red(), turns).await;
    stage.until_step(id, Step::Fix).await;
    sleep(LONG / 2).await;
    stage.world.truth().plan.needs_fix = false;
    (stage, id)
}

fn assert_is_about_the_files(job: &StepJob) {
    let words = &job.instructions;
    for part in [
        "still has changes of an earlier try",
        "Compare the folder with the newest commit",
        "`answers` is an empty list",
        "Never weaken a check",
        "`cannot`",
    ] {
        assert!(words.contains(part), "{part} is missing in:\n{words}");
    }
    for wrong in ["`failed_checks`", "go on from there"] {
        assert!(!words.contains(wrong), "{wrong} is in:\n{words}");
    }
}

#[tokio::test(start_paused = true)]
async fn an_agent_finishes_what_a_try_has_left_half_done() {
    let (stage, id) = after(stalls(), [Turn::builds("+end"), finds_nothing()]).await;
    stage.until_phase(id, Phase::Clean).await;
    assert_eq!(pushed(&stage), "start+form+half+end");
    assert_eq!(jobs(&stage).len(), 6);
    assert_is_about_the_files(&jobs(&stage)[4]);
}

/// Then there is nothing to push, and nobody has to review it.
#[tokio::test(start_paused = true)]
async fn an_agent_can_take_back_what_a_try_has_left() {
    let takes_back = Turn {
        removes: "+half",
        ..Turn::builds("")
    };
    let (stage, id) = after(stalls(), [takes_back]).await;
    stage.until_phase(id, Phase::Clean).await;
    assert_eq!(pushed(&stage), "start+form");
    assert_eq!(jobs(&stage).len(), 5);
}

/// The cause of the question is over, so the user goes on, as it says.
#[tokio::test(start_paused = true)]
async fn the_files_of_an_agent_that_gave_up_are_not_finished() {
    let (stage, id) = after(gives_up(), [Turn::builds("+end"), finds_nothing()]).await;
    stage.until_held(id).await;
    stage.wish(id, Wish::Go).await;
    stage.until_phase(id, Phase::Clean).await;
    assert_eq!(pushed(&stage), "start+form+half+end");
    assert_is_about_the_files(&jobs(&stage)[4]);
}

#[tokio::test(start_paused = true)]
async fn the_files_of_an_agent_that_died_with_the_engine_are_not_finished() {
    let never = Turn::builds("+never");
    let (mut stage, id) = after(never, [Turn::builds("+end"), finds_nothing()]).await;
    stage.kill();
    let half_done = |truth: &mut Truth| {
        let folder = truth.folders.get_mut("feat/pay-1").expect("a folder");
        folder.files.push_str("+half");
    };
    half_done(&mut stage.world.truth());
    stage.start().await;
    stage.until_phase(id, Phase::Clean).await;
    assert_eq!(pushed(&stage), "start+form+half+end");
    assert_is_about_the_files(&jobs(&stage)[4]);
}

/// It would cost money for nothing.
#[tokio::test(start_paused = true)]
async fn no_agent_starts_if_a_try_has_left_nothing() {
    let (stage, id) = after(Turn::ends(StepEnd::Stalled), []).await;
    stage.until_phase(id, Phase::Clean).await;
    assert_eq!(jobs(&stage).len(), 4);
}

/// The question about them comes when the folder is in order again.
#[tokio::test(start_paused = true)]
async fn half_done_files_come_before_a_question_about_the_description() {
    let mut words = finding("No refunds", "high");
    words["about"] = "not_described".into();
    let finds = review("met", &json!([words]), &json!([]));
    let turns = [finds, stalls(), Turn::builds("+end"), says("gone")];
    let (stage, id) = office_in(red(), turns).await;
    stage.until_step(id, Step::Fix).await;
    sleep(LONG / 2).await;
    stage.world.truth().plan.needs_fix = false;
    stage.until_phase(id, Phase::Clean).await;
    assert_eq!(pushed(&stage), "start+form+half+end");
    assert_is_about_the_files(&jobs(&stage)[4]);
}

/// An agent couldn't solve the conflict in the folder. A new merge would throw away what
/// is solved already.
#[tokio::test(start_paused = true)]
async fn a_word_of_the_user_does_not_begin_a_merge_anew() {
    let plan = Plan {
        has_moved_main: true,
        ..plan()
    };
    let turns = [finds_nothing(), gives_up(), Turn::builds("+main")];
    let (stage, id) = office_in(plan, turns).await;
    stage.until_held(id).await;
    stage.wish(id, Wish::SendBack("Take ours".into())).await;
    stage.until_step(id, Step::Fix).await;
    let steps = stage.steps(id);
    let merges = steps.iter().filter(
        |line| matches!(&line.part, StepPart::Began(record) if record.step == Step::MergeMain),
    );
    assert_eq!(merges.count(), 1);
}
