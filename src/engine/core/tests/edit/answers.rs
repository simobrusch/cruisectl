//! What Jira tells along with a saved change.

use super::*;
use crate::domain::{ESTIMATE, Notice, Replaced, StoryAnswer};

#[tokio::test(start_paused = true)]
async fn a_text_that_was_replaced_unseen_is_shown_and_not_undone_blindly() {
    let e = editor().await;
    e.t.fake.on_saved(|saved| {
        saved.replaced.push(Replaced {
            field: TITLE.into(),
            who: "Lena".into(),
            text: "What Lena wrote".into(),
        });
    });
    let page = e.titled("Mine").await;
    let StoryAnswer::Replaced(Notice { text, .. }) = e.send(&page).await else {
        panic!("a text of somebody else")
    };
    assert!(
        text.contains("“Title” by Lena:\n│ What Lena wrote"),
        "{text}"
    );
    let result = &e.t.now().log[0].result;
    assert!(
        result.contains("A change by Lena was replaced: “Title”."),
        "{result}"
    );
    assert_eq!((e.stages(), e.on_disk().len()), (vec![], 0));

    let undone = e.t.undo().await;
    assert!(
        matches!(&undone, Failed(why) if why.starts_with("Not undone")),
        "{undone:?}"
    );
    assert_eq!(e.jira(KEY).await.title, "Mine");
}

#[tokio::test(start_paused = true)]
async fn what_jira_did_not_take_stays_as_a_change() {
    let e = editor().await;
    let mut page = e.titled("Mine").await;
    page.input.text = "My text".into();
    page.input.estimate = Some(8.0);
    e.t.fake.on_saved(|saved| {
        saved.now.remove(ESTIMATE);
        saved.before.remove(ESTIMATE);
        saved.refused = vec![(ESTIMATE.into(), "Not on this board.".into())];
    });
    let StoryAnswer::Partly {
        page: left,
        replaced: None,
    } = e.send(&page).await
    else {
        panic!("not all of it")
    };
    let (id, why) = (left.id, &left.notes[0]);
    assert!(
        why.contains("Not saved: “Estimate”. Not on this board."),
        "{why}"
    );
    assert_ne!(id, page.id, "it starts from another story now");
    assert_eq!(e.stages(), [EditStage::Writing]);
    let [left] = &e.on_disk()[..] else {
        panic!("one edit")
    };
    let (_, after) = left.story.changes(&left.input);
    let fields: Vec<&str> = after.keys().map(String::as_str).collect();
    assert_eq!((left.id, fields), (id, vec![ESTIMATE]));
}

#[tokio::test(start_paused = true)]
async fn doubts_about_a_saved_change_are_said() {
    let e = editor().await;
    e.t.fake.on_saved(|saved| {
        saved.is_unchecked = true;
        saved.differs = vec![TITLE.into()];
    });
    let page = e.titled("Mine").await;
    let text = "Saved PAY-157. Jira has something else than you typed in: “Title”. Look at it. \
                It's unknown whether somebody else saved the same at that moment.";
    assert_eq!(e.send(&page).await, done(text));
}
