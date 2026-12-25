//! A story that an AI wrote goes again, but only if nobody touched it.

use super::*;

async fn made() -> (Author, Uuid) {
    let a = author().await;
    let result = ended(a.ask(write(NOTE)).await);
    let id = result.made[0].id;
    (a, id)
}

fn back(id: Uuid, confirmed: bool) -> AiRequest {
    AiRequest::TakeBack { id, confirmed }
}

fn has_story(a: &Author) -> bool {
    a.w.t.now().stories.iter().any(|x| x.key.0 == "PAY-201")
}

#[tokio::test(start_paused = true)]
async fn an_untouched_story_goes_after_a_yes() {
    let (a, id) = made().await;

    let question = "Delete PAY-201 from Jira? Its text is gone then.\n│ Pay by invoice";
    let answer = a.ask(back(id, false)).await;
    assert_eq!(answer, StoryAnswer::NeedsConfirmation(question.into()));
    assert_eq!((a.w.count("delete"), has_story(&a)), (0, true));

    assert_eq!(a.ask(back(id, true)).await, done("PAY-201 is deleted."));
    assert!(!has_story(&a) && a.w.stages().is_empty());
    let log = &a.w.t.now().log[0];
    assert_eq!((&*log.what, &*log.result), ("take back a story", "ok"));

    // A second yes finds nothing to delete.
    let again = a.ask(back(id, true)).await;
    assert!(matches!(again, StoryAnswer::Stays(_)), "{again:?}");
}

#[tokio::test(start_paused = true)]
async fn a_changed_story_is_not_taken_back() {
    let (a, id) = made().await;
    let to = Action::SetSprint {
        keys: vec![key("PAY-201")],
        sprint: Some(43),
    };
    a.w.t.act(to).await;

    for confirmed in [false, true] {
        let answer = a.ask(back(id, confirmed)).await;
        let why = "Somebody has changed PAY-201 since it was created, so it stays.";
        assert_eq!(answer, StoryAnswer::Stays(why.into()));
    }
    assert!(has_story(&a));
}

#[tokio::test(start_paused = true)]
async fn a_lost_answer_to_a_deletion_is_not_repeated() {
    let (a, id) = made().await;
    a.w.t.fake.on_take_back(lost(0));

    let answer = a.ask(back(id, true)).await;

    let why = "Jira's answer got lost, so it's unclear whether PAY-201 is deleted.";
    assert_eq!(answer, StoryAnswer::Stays(why.into()));
    wait_ms(120_000).await;
    assert_eq!(a.w.count("delete"), 1);
}

#[tokio::test(start_paused = true)]
async fn only_a_story_from_here_can_be_taken_back() {
    let (a, _) = made().await;

    let answer = a.ask(back(Uuid::from_u128(1), true)).await;

    assert!(matches!(answer, StoryAnswer::Stays(_)), "{answer:?}");
    assert_eq!(a.w.count("delete"), 0);
}

/// Another try can work, so the window goes on offering it.
#[tokio::test(start_paused = true)]
async fn a_try_that_never_reached_jira_is_not_the_last_one() {
    let (a, id) = made().await;
    a.w.t.engine.lock().stop.is_on = true;

    let answer = a.ask(back(id, true)).await;

    assert!(matches!(answer, StoryAnswer::Failed(_)), "{answer:?}");
    assert!(has_story(&a));
}
