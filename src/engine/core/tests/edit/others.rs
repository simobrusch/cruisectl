//! What a colleague saved between our look at a story and our change of it is
//! gone from the story, so the user has to see it.

use serde_json::json;

use super::real::{Office, document, office};
use super::*;
use crate::domain::{Notice, StoryPage, StoryRequest, TEXT};
use crate::jira::fake::Reply as Answer;
use crate::jira::fake::writes::Loss;

const UNKNOWN: &str = "It's unknown whether somebody else saved the same at that moment.";
const POINTS: &str = "customfield_10016";

async fn titled(o: &Office, title: &str) -> StoryPage {
    let mut page = o.open().await;
    page.input.title = title.into();
    page
}

/// Lena writes a title right before the next change gets there.
fn in_the_gap(o: &Office) {
    o.server.edit(|data| {
        data.writes.just_before = Some(|data| data.lena_writes(1, TITLE, json!("What Lena wrote")));
    });
}

fn text_of(answer: &StoryAnswer) -> &str {
    match answer {
        StoryAnswer::Replaced(Notice { text, .. }) | StoryAnswer::Done(text) => text,
        StoryAnswer::NotSent { why, .. } => why,
        other => panic!("a text, not {other:?}"),
    }
}

#[tokio::test(start_paused = true)]
async fn a_history_that_comes_late_is_waited_for() {
    let o = office(&["One"]).await;
    let page = titled(&o, "Mine").await;
    in_the_gap(&o);
    o.server.edit(|data| {
        data.writes.meanwhile = Some(|data| data.forms.old_history.set(1));
    });
    let answer = o.ask(send(&page, false)).await;
    assert!(
        matches!(&answer, StoryAnswer::Replaced(notice) if notice.text.contains("What Lena wrote")),
        "{answer:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn a_history_without_our_entry_is_unknown() {
    let o = office(&["One"]).await;
    let page = titled(&o, "Mine").await;
    in_the_gap(&o);
    o.server.edit(|data| {
        data.writes.meanwhile = Some(|data| data.forms.old_history.set(9));
    });
    let answer = o.ask(send(&page, false)).await;
    assert!(text_of(&answer).contains(UNKNOWN), "{answer:?}");
    // Nobody knows what an undo would bring back.
    let undone = o.e.t.undo().await;
    assert!(matches!(undone, Failed(_)), "{undone:?}");
}

#[tokio::test(start_paused = true)]
async fn after_a_lost_answer_the_replaced_text_is_shown_too() {
    let o = office(&["One"]).await;
    let page = titled(&o, "Mine").await;
    in_the_gap(&o);
    o.server.edit(|data| data.writes.loss = Some(Loss::AfterIt));
    let answer = o.ask(send(&page, false)).await;
    assert!(
        matches!(&answer, StoryAnswer::Replaced(notice) if notice.text.contains("What Lena wrote")),
        "{answer:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn an_undo_shows_what_it_replaced() {
    let o = office(&["One"]).await;
    let page = titled(&o, "Mine").await;
    o.ask(send(&page, false)).await;
    in_the_gap(&o);
    let undone = format!("{:?}", o.e.t.undo().await);
    assert!(undone.contains("What Lena wrote"), "{undone}");
}

#[tokio::test(start_paused = true)]
async fn a_refused_estimate_hides_no_replaced_text() {
    let o = office(&["One"]).await;
    o.server.edit(|data| {
        data.hide(POINTS);
        let path = "/rest/agile/1.0/issue/10001/estimation";
        data.once(path, Answer::error(400, "No."));
    });
    let mut page = titled(&o, "Mine").await;
    page.input.estimate = Some(8.0);
    in_the_gap(&o);
    let answer = format!("{:?}", o.ask(send(&page, false)).await);
    assert!(answer.contains("What Lena wrote"), "{answer}");
    assert!(answer.contains("Not saved: “Estimate”. No."), "{answer}");
}

#[tokio::test(start_paused = true)]
async fn a_later_change_of_the_user_in_the_browser_replaced_nothing() {
    let o = office(&["One"]).await;
    let page = titled(&o, "Mine").await;
    o.server.edit(|data| {
        data.writes.meanwhile = Some(|data| data.i_write(1, TITLE, json!("Mine, later")));
    });
    let answer = o.ask(send(&page, false)).await;
    assert!(matches!(answer, StoryAnswer::Done(_)), "{answer:?}");
}

/// Both entries are ours, and a description can't be told by its text.
#[tokio::test(start_paused = true)]
async fn two_descriptions_of_the_user_are_unknown() {
    let o = office(&["One"]).await;
    let mut page = o.open().await;
    page.input.text = "Mine".into();
    o.server.edit(|data| {
        data.writes.meanwhile = Some(|data| data.i_write(1, TEXT, document(&["Later"])));
    });
    let answer = o.ask(send(&page, false)).await;
    assert!(text_of(&answer).contains(UNKNOWN), "{answer:?}");
}

/// The look comes later, when no window waits for the answer.
#[tokio::test(start_paused = true)]
async fn a_replaced_text_waits_until_a_window_has_shown_it() {
    for is_restarted in [false, true] {
        let o = office(&["One"]).await;
        let mut page = titled(&o, "Mine").await;
        in_the_gap(&o);
        o.server.edit(|data| {
            data.writes.loss = Some(Loss::AfterIt);
            data.writes.meanwhile = Some(|data| {
                let offline = || Answer::error(503, "Not now.");
                for _ in 0..4 {
                    data.once("/rest/api/3/issue/PAY-1", offline());
                }
            });
        });
        let answer = o.ask(send(&page, false)).await;
        page = followed(&page, answer);
        assert_eq!(o.e.stages(), [EditStage::Unclear]);
        let o = if is_restarted { o.restarted().await } else { o };
        for _ in 0..4 {
            wait_ms(120_000).await;
            o.e.t.engine.sync().await;
        }
        wait_ms(5000).await;
        assert_eq!(o.e.stages(), [EditStage::Replaced], "{is_restarted}");

        // A window that is still open, or a new one.
        let answer = if is_restarted {
            o.ask(StoryRequest::Edit { key: key("PAY-1") }).await
        } else {
            o.ask(send(&page, false)).await
        };
        assert!(
            matches!(&answer, StoryAnswer::Replaced(notice) if notice.text.contains("│ What Lena wrote")),
            "{answer:?}"
        );
        assert_eq!((o.e.stages(), o.e.on_disk().len()), (vec![], 0));
    }
}
