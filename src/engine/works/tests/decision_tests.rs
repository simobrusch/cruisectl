//! What the user decides about the findings of a reviewer, and what they are asked.

use serde_json::json;

use super::review_tests::*;
use super::*;
use crate::domain::review::{Decision, FindingState};

fn small() -> Turn {
    let finding = finding("An odd name", "low");
    review("met", &json!([finding]), &json!([]))
}

async fn until_clean_or_held(stage: &Stage, id: WorkId) -> Work {
    let rests = |work: &Work| work.hold.is_some() || work.phase == Phase::Clean;
    stage
        .until(id, "clean or held", |state| rests(&state.saved.work))
        .await;
    stage.work(id)
}

/// Otherwise the wish would be lost, and the work would be clean.
#[tokio::test(start_paused = true)]
async fn the_user_decides_again_if_nobody_can_read_their_word() {
    let broken = "json = 'x'";
    let newer = "json = json_set(json, '$.version', 2)";
    let odd = "json = json_set(json, '$.json', 'Perhaps')";
    for damage in [broken, newer, odd] {
        for answer in [Decision::Wants, leaves("It is a joke")] {
            let turns = [small(), Turn::fixes("+name"), says("gone")];
            let (mut stage, id) = office(turns).await;
            stage.until_phase(id, Phase::Clean).await;
            let point = point(&stage, id);
            let decide = |decision| stage.works.decide(id, point.clone(), decision);
            assert_eq!(decide(leaves("Not now")).await, Ok(()));
            stage.damage(&format!(
                "UPDATE findings SET {damage} WHERE id != 'review'"
            ));

            until_disputed(&stage, id).await;
            stage.restart().await;
            until_disputed(&stage, id).await;

            let is_wanted = answer == Decision::Wants;
            let decided = stage.works.decide(id, point, answer).await;
            assert_eq!(decided, Ok(()));
            stage.until_phase(id, Phase::Clean).await;
            let (count, agents) = if is_wanted { (3, 5) } else { (2, 3) };
            assert_eq!(notes(&stage, id).len(), count);
            assert_eq!(jobs(&stage).len(), agents, "{damage}");
        }
    }
}

/// Of a finding that the reviewer agreed to leave, too.
#[tokio::test(start_paused = true)]
async fn a_lost_wish_counts_more_than_two_agents_that_agree() {
    let (stage, id) = office([finds_one(), rejects(WHY), says("gone")]).await;
    stage.until_phase(id, Phase::Clean).await;
    let point = point(&stage, id);
    let wants = stage.works.decide(id, point, Decision::Wants).await;
    assert_eq!(wants, Ok(()));
    stage.damage("UPDATE findings SET json = 'x' WHERE id != 'review'");
    until_disputed(&stage, id).await;
}

#[tokio::test(start_paused = true)]
async fn nobody_can_have_a_finding_fixed_that_is_gone() {
    let (stage, id) = office([finds_one(), Turn::fixes("+yen"), says("gone")]).await;
    stage.until_phase(id, Phase::Clean).await;
    let state = only_finding(&stage, id).state;
    assert!(matches!(state, FindingState::Gone { .. }));

    let wants = stage
        .works
        .decide(id, point(&stage, id), Decision::Wants)
        .await;

    let text = "The reviewer doesn't see this any more, so nothing was changed. If it is still \
        wrong, write what, and send the work back.";
    assert_eq!(wants, Err(text.into()));
    assert_eq!(
        notes(&stage, id).len(),
        2,
        "the review and the word of the writer"
    );
    assert_eq!(stage.work(id).phase, Phase::Clean);
}

/// A second window still shows the question by then.
#[tokio::test(start_paused = true)]
async fn an_answered_question_is_not_the_one_of_now() {
    let (stage, id) = office([finds_one(), rejects(WHY), says("still_there")]).await;
    until_disputed(&stage, id).await;
    let (point, seen) = (point(&stage, id), stage.work(id).since);

    let decided = stage.works.decide(id, point.clone(), leaves("Later")).await;

    assert_eq!(decided, Ok(()));
    assert!(stage.work(id).since > seen);
    // Whoever has seen that may still change their mind.
    let seen = until_clean_or_held(&stage, id).await.since;
    let again = stage.works.decide(id, point, leaves("Never")).await;
    assert_eq!(again, Ok(()));
    assert!(stage.work(id).since > seen);
}

/// The question stays the same one until all of it is answered.
#[tokio::test(start_paused = true)]
async fn an_answer_to_one_of_two_disputes_is_not_replaced() {
    let two = json!([
        finding("It forgets yen", "high"),
        finding("It pays twice", "high")
    ]);
    let answers = json!([
        { "number": 1, "now": "still_there", "line": null, "words": "Look" },
        { "number": 2, "now": "still_there", "line": null, "words": "Look" },
    ]);
    let turns = [
        review("met", &two, &json!([])),
        rejects_all(WHY, 2),
        review("met", &json!([]), &answers),
    ];
    let (stage, id) = office(turns).await;
    let Hold::Needs(Need::Disputed(points)) = stage.until_held(id).await else {
        panic!("no question");
    };
    let [first, second] = &points[..] else {
        panic!("{points:?}");
    };
    let decide = |point: &Open, decision| stage.works.decide(id, point.clone(), decision);
    assert_eq!(decide(first, leaves("Later")).await, Ok(()));

    let replaced = decide(first, Decision::Wants).await;

    let text = "This is decided already, so nothing was changed. If you want to change it, decide \
        the other points first.";
    assert_eq!(replaced, Err(text.into()));
    assert_eq!(decide(second, leaves("Later")).await, Ok(()));
    stage.until_phase(id, Phase::Clean).await;
}

/// It is in no question, but the user can see it.
#[tokio::test(start_paused = true)]
async fn a_small_finding_can_be_left_while_another_one_is_asked_about() {
    let two = json!([
        finding("It forgets yen", "high"),
        finding("An odd name", "low")
    ]);
    let answers = json!([
        { "number": 1, "now": "still_there", "line": null, "words": "Look" },
        { "number": 2, "now": "still_there", "line": null, "words": "Look" },
    ]);
    let turns = [
        review("met", &two, &json!([])),
        rejects(WHY),
        review("met", &json!([]), &answers),
    ];
    let (stage, id) = office(turns).await;
    let asked = stage.until_held(id).await;
    let small = Open::Finding(kept(&stage, id).findings[1].id.clone());

    let left = stage.works.decide(id, small, leaves("It is a joke")).await;

    assert_eq!(left, Ok(()));
    assert_eq!(stage.work(id).hold, Some(asked));
}

/// The word of the user counts, whatever the reviewer says at that moment.
#[tokio::test(start_paused = true)]
async fn a_decision_during_a_review_counts() {
    let turns = [finds_one(), Turn::fixes("+yen"), says("still_there")];
    let (stage, id) = office(turns).await;
    stage.until_step(id, Step::Fix).await;
    let point = point(&stage, id);
    stage.until_step(id, Step::Review).await;
    let decided = stage.works.decide(id, point, leaves("Later")).await;
    assert_eq!(decided, Ok(()));
    stage.until_phase(id, Phase::Clean).await;
}
