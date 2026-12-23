//! What a story gets once Jira has made it.

use super::*;

async fn estimated(sprint: Option<u64>) -> (Writer, StoryPage) {
    let w = writer().await;
    let mut page = w.written(sprint).await;
    page.input.estimate = Some(5.0);
    (w, page)
}

const UNKNOWN: &str = "Issue 'PAY-201' does not exist on the board 'PAY board'";

fn unknown_to_the_board(error: fn(String) -> PortError) -> fake::Reply {
    failing(error(UNKNOWN.into()))
}

#[tokio::test(start_paused = true)]
async fn the_estimate_goes_with_the_story() {
    let (w, page) = estimated(None).await;

    assert_eq!(w.send(&page).await, done("Created PAY-201."));

    assert_eq!(w.t.story("PAY-201").points, Some(5.0));
    assert_eq!(w.count("estimate"), 0);
}

#[tokio::test(start_paused = true)]
async fn a_board_that_doesnt_know_the_story_yet_is_asked_again() {
    let (w, page) = estimated(Some(43)).await;
    w.t.fake
        .on_estimate(unknown_to_the_board(PortError::NotYet));
    w.t.fake.on_change(unknown_to_the_board(PortError::Refused));
    let fake = w.t.fake.clone();
    tokio::spawn(async move {
        wait_ms(3_000).await;
        fake.on_estimate(after(0));
        wait_ms(3_000).await;
        fake.on_change(after(0));
    });

    assert_eq!(w.send(&page).await, done("Created PAY-201."));

    let story = w.t.story("PAY-201");
    assert_eq!((story.points, story.sprint), (Some(5.0), Some(43)));
    // At once, after 1 and after 3 more seconds.
    assert_eq!(w.count("estimate"), 3);
}

#[tokio::test(start_paused = true)]
async fn only_after_the_last_try_something_is_missing() {
    let (w, page) = estimated(None).await;
    w.t.fake
        .on_estimate(unknown_to_the_board(PortError::NotYet));

    let answer = w.send(&page).await;

    let text = "PAY-201 was created, but not all of it. The estimate wasn't saved: \
                Issue 'PAY-201' does not exist on the board 'PAY board'";
    assert_eq!(answer, StoryAnswer::Failed(text.into()));
    assert_eq!((w.count("estimate"), w.count("create")), (4, 1));
}

/// It may have worked, and someone else may have changed it since.
#[tokio::test(start_paused = true)]
async fn an_estimate_without_an_answer_isnt_sent_again() {
    let (w, page) = estimated(None).await;
    let lost = PortError::NoAnswer("Jira's answer got lost.".into());
    w.t.fake.on_estimate(failing(lost));

    let answer = w.send(&page).await;

    let StoryAnswer::Failed(text) = &answer else {
        panic!("something missing, not {answer:?}")
    };
    assert!(text.contains("It's unclear whether this worked."), "{text}");
    assert_eq!(w.count("estimate"), 1);
}
