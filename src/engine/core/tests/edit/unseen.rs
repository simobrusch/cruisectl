//! A replaced text whose window was gone before the answer. The next window has to
//! show it.

use serde_json::json;

use super::real::{Office, office};
use super::*;
use crate::domain::{StoryPage, StoryRequest};
use crate::jira::fake::Reply as Answer;
use crate::jira::fake::writes::Loss;

const POINTS: &str = "customfield_10016";
const THEIRS: &str = "│ What Lena wrote";

async fn titled(o: &Office, title: &str) -> StoryPage {
    let mut page = o.open().await;
    page.input.title = title.into();
    page
}

fn in_the_gap(o: &Office) {
    o.server.edit(|data| {
        data.writes.just_before = Some(|data| data.lena_writes(1, TITLE, json!("What Lena wrote")));
    });
}

/// The next window opens the story, before and after a restart of the engine.
async fn is_shown_next(o: Office) {
    assert_eq!(o.e.stages(), [EditStage::Replaced]);
    let edit = || StoryRequest::Edit { key: key("PAY-1") };
    let answer = format!("{:?}", o.unseen(edit()).await);
    assert!(answer.contains(THEIRS), "{answer}");
    let o = o.restarted().await;
    let answer = format!("{:?}", o.ask(edit()).await);
    assert!(answer.contains(THEIRS), "{answer}");
    let answer = format!("{:?}", o.ask(edit()).await);
    assert!(!answer.contains(THEIRS), "it was shown: {answer}");
}

#[tokio::test(start_paused = true)]
async fn after_a_normal_save() {
    let o = office(&["One"]).await;
    let page = titled(&o, "Mine").await;
    in_the_gap(&o);
    o.unseen(send(&page, false)).await;
    is_shown_next(o).await;
}

#[tokio::test(start_paused = true)]
async fn after_a_lost_answer() {
    let o = office(&["One"]).await;
    let page = titled(&o, "Mine").await;
    in_the_gap(&o);
    o.server.edit(|data| data.writes.loss = Some(Loss::AfterIt));
    o.unseen(send(&page, false)).await;
    is_shown_next(o).await;
}

#[tokio::test(start_paused = true)]
async fn after_a_refused_estimate() {
    let o = office(&["One"]).await;
    o.server.edit(|data| {
        data.hide(POINTS);
        let path = "/rest/agile/1.0/issue/10001/estimation";
        data.once(path, Answer::error(400, "No."));
    });
    let mut page = titled(&o, "Mine").await;
    page.input.estimate = Some(8.0);
    in_the_gap(&o);
    o.unseen(send(&page, false)).await;
    is_shown_next(o).await;
}

#[tokio::test(start_paused = true)]
async fn after_an_undo() {
    let o = office(&["One"]).await;
    let page = titled(&o, "Mine").await;
    o.ask(send(&page, false)).await;
    in_the_gap(&o);
    o.e.t.undo().await;
    is_shown_next(o).await;
}

/// Throwing the own text away throws nothing away that somebody else wrote.
#[tokio::test(start_paused = true)]
async fn after_the_change_was_thrown_away() {
    let o = office(&["One"]).await;
    o.server.edit(|data| {
        data.hide(POINTS);
        let path = "/rest/agile/1.0/issue/10001/estimation";
        data.once(path, Answer::error(400, "No."));
    });
    let mut page = titled(&o, "Mine").await;
    page.input.estimate = Some(8.0);
    in_the_gap(&o);
    let answer = o.unseen(send(&page, false)).await;
    let page = followed(&page, answer);
    let drop = StoryRequest::Drop {
        id: page.id,
        seen: Some(vec![page.version]),
        known: None,
        texts: Vec::new(),
    };
    o.unseen(drop).await;
    is_shown_next(o).await;
}

/// The user has begun another change meanwhile. The replaced text comes first.
#[tokio::test(start_paused = true)]
async fn an_undo_and_a_change_that_was_typed_meanwhile() {
    let o = office(&["One"]).await;
    let page = titled(&o, "Mine").await;
    o.ask(send(&page, false)).await;
    let page = titled(&o, "Another one of mine").await;
    o.ask(keep(&page)).await;
    in_the_gap(&o);
    o.e.t.undo().await;

    let edit = || StoryRequest::Edit { key: key("PAY-1") };
    let answer = o.ask(edit()).await;
    assert!(format!("{answer:?}").contains(THEIRS), "{answer:?}");
    assert_eq!(o.open().await.input.title, "Another one of mine");
}

/// Two things to say: what was replaced, and that an older change can still arrive.
#[tokio::test(start_paused = true)]
async fn throwing_it_away_tells_both() {
    let o = office(&["One"]).await;
    o.server
        .edit(|data| data.writes.loss = Some(Loss::BeforeIt));
    let page = titled(&o, "Mine").await;
    o.ask(send(&page, false)).await;
    let (o, page) = partly_saved(o).await;
    let answer = format!("{:?}", o.ask(throw_away(&page)).await);
    assert!(answer.contains("can still arrive"), "{answer}");
    assert!(answer.contains(THEIRS), "{answer}");
}

/// A change with a refused estimate, which replaced something.
async fn partly_saved(o: Office) -> (Office, StoryPage) {
    o.server.edit(|data| {
        data.hide(POINTS);
        let path = "/rest/agile/1.0/issue/10001/estimation";
        data.once(path, Answer::error(400, "No."));
    });
    let mut page = titled(&o, "Mine").await;
    page.input.estimate = Some(8.0);
    in_the_gap(&o);
    let answer = o.unseen(send(&page, false)).await;
    let page = followed(&page, answer);
    (o, page)
}

/// Jira took a part, and then the connection broke.
#[tokio::test(start_paused = true)]
async fn after_a_refused_estimate_without_a_new_look_at_the_story() {
    let o = office(&["One"]).await;
    o.server.edit(|data| {
        data.writes.meanwhile = Some(|data| {
            let path = "/rest/api/3/issue/PAY-1/editmeta";
            data.once(path, Answer::error(500, "No."));
        });
    });
    let (o, _) = partly_saved(o).await;
    o.server.edit(|data| data.writes.meanwhile = None);
    is_shown_next(o).await;
}
