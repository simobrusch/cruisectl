//! Changes of stories that Jira has, from the first letter until Jira has them.

mod answers;
mod losses;
mod others;
mod real;
mod support;
mod sure;
mod two_people;
mod undoing;
mod unseen;
mod windows;

use super::fake::{Reply, after, failing};
use super::*;
use crate::domain::{EditStage, StoryAnswer, StoryKey, TITLE};
use crate::story_draft::EditState;

use self::support::done;
use self::support::*;

const LOST: &str = "Jira's answer got lost, so it's unclear whether the change was saved. \
                    cruisectl looks for it, and your text stays here until then.";

fn lost(takes: usize) -> Reply {
    Reply {
        takes,
        ..failing(PortError::NoAnswer("No answer.".into()))
    }
}

#[tokio::test(start_paused = true)]
async fn a_change_is_on_disk_before_it_is_sent_and_gone_once_jira_has_it() {
    let e = editor().await;
    e.t.fake.on_edit(after(3));
    let page = e.titled("Refunds in one click").await;
    let (engine, me, request) = (e.t.engine.clone(), e.t.me, send(&page, false));
    let sending = tokio::spawn(async move { engine.story(me, None, request).await });
    while e.count("edit") == 0 {
        wait_ms(10).await;
    }
    assert_eq!(e.stages(), [EditStage::Saving]);
    let [edit] = &e.on_disk()[..] else {
        panic!("one edit")
    };
    assert!(matches!(edit.state, EditState::Sent(_)), "{:?}", edit.state);

    assert_eq!(sending.await.expect("no panic"), done("Saved PAY-157."));
    assert_eq!((e.stages(), e.on_disk().len()), (vec![], 0));
    assert_eq!(e.t.story(KEY).title, "Refunds in one click");
    assert_eq!(e.count("edit PAY-157: summary"), 1);
    let log = &e.t.now().log[0];
    let what = "edit. Title: Improve errors → Refunds in one click";
    assert_eq!((&*log.what, log.target.as_deref()), (what, Some(KEY)));
    assert_eq!(log.result, "Saved PAY-157.");
}

#[tokio::test(start_paused = true)]
async fn the_log_has_short_values_but_never_the_description() {
    let e = editor().await;
    let mut page = e.open().await;
    page.input.text = "Nobody should find this in the log.".into();
    page.input.estimate = Some(8.0);
    page.input
        .fields
        .insert("labels".into(), serde_json::json!(["checkout"]));
    e.send(&page).await;
    let what = &e.t.now().log[0].what;
    assert!(what.contains("Description changed"), "{what}");
    assert!(what.contains("→ 8"), "{what}");
    assert!(what.contains("Labels: nothing → checkout"), "{what}");
    assert!(!what.contains("Nobody"), "{what}");
}

#[tokio::test(start_paused = true)]
async fn what_was_typed_survives_a_crash_and_is_offered_again() {
    let e = editor().await;
    let page = e.titled("Refunds").await;
    e.ask(keep(&page)).await;
    assert_eq!(e.stages(), [EditStage::Writing]);

    let e = e.restarted().await;
    assert_eq!(e.stages(), [EditStage::Writing]);
    let again = e.open().await;
    assert_eq!((again.id, &again.input), (page.id, &page.input));
    assert!(again.edit.expect("an edit").is_changed);
    assert_eq!(e.count("edit"), 0);
}

#[tokio::test(start_paused = true)]
async fn a_crash_while_jira_saves_is_settled_by_a_look() {
    for takes in [0, 1] {
        let e = editor().await;
        e.t.fake.on_edit(Reply {
            delay: Duration::from_secs(1000),
            ..lost(takes)
        });
        let page = e.titled("Refunds").await;
        let (engine, me, request) = (e.t.engine.clone(), e.t.me, send(&page, false));
        let sending = tokio::spawn(async move { engine.story(me, None, request).await });
        while e.count("edit") == 0 {
            wait_ms(10).await;
        }
        wait_ms(10).await;

        let e = e.restarted().await;
        sending.abort();
        e.t.engine.sync().await;
        wait_ms(5000).await;
        if takes == 1 {
            assert_eq!((e.stages(), e.on_disk().len()), (vec![], 0));
        } else {
            assert_eq!(e.stages(), [EditStage::Writing]);
            let note = &e.open().await.notes[0];
            assert!(
                note.contains("It doesn't have your change of: “Title”."),
                "{note}"
            );
        }
        assert_eq!(e.count("edit"), 1, "never sent again by itself");
    }
}

#[tokio::test(start_paused = true)]
async fn a_lost_answer_is_neither_done_nor_failed_until_a_look() {
    let e = editor().await;
    e.t.fake.on_edit(lost(1));
    e.t.fake.on_find(failing(PortError::Offline));
    let page = e.titled("Refunds").await;
    let answer = e.send(&page).await;
    assert_eq!(answer, not_sent(&page, LOST));
    assert_eq!(e.stages(), [EditStage::Unclear]);

    e.t.fake.on_find(Reply::default());
    e.t.engine.sync().await;
    wait_ms(5000).await;
    assert_eq!((e.stages(), e.on_disk().len()), (vec![], 0));
    let result = &e.t.now().log[0].result;
    assert!(
        result.contains("got lost, but the story has it"),
        "{result}"
    );
}

#[tokio::test(start_paused = true)]
async fn after_a_lost_answer_the_user_hears_what_jira_has() {
    let e = editor().await;
    e.t.fake.on_edit(lost(0));
    let page = e.titled("Refunds").await;
    let StoryAnswer::NotSent { why, .. } = e.send(&page).await else {
        panic!("not saved")
    };
    assert!(
        why.contains("It doesn't have your change of: “Title”."),
        "{why}"
    );
    // Now it works.
    e.t.fake.on_edit(Reply::default());
    assert_eq!(e.send(&page).await, done("Saved PAY-157."));

    e.t.fake.on_edit(lost(1));
    let page = e.titled("Refunds again").await;
    let answer = e.send(&page).await;
    let text = "Saved PAY-157. Jira's answer got lost, but the story has it.";
    assert_eq!(answer, done(text));
}

#[tokio::test(start_paused = true)]
async fn a_refused_change_stays_with_the_reason() {
    let e = editor().await;
    let why = "PAY-157 isn't in Jira any more, or you may not see it now.";
    e.t.fake.on_edit(failing(PortError::Refused(why.into())));
    let page = e.titled("Refunds").await;
    assert_eq!(e.send(&page).await, not_sent(&page, why));
    assert_eq!(e.stages(), [EditStage::Writing]);
    let e = e.restarted().await;
    assert_eq!(e.open().await.notes[0], why);
}

#[tokio::test(start_paused = true)]
async fn a_change_of_the_same_field_asks_and_another_one_stays() {
    let e = editor().await;
    let page = e.titled("Mine").await;
    e.elsewhere(|input| {
        input.title = "Theirs".into();
        input.estimate = Some(13.0);
    })
    .await;
    let StoryAnswer::NeedsConfirmation(text) = e.send(&page).await else {
        panic!("a question")
    };
    assert!(text.contains("In Jira now:\n│ Theirs"), "{text}");
    assert!(text.contains("Yours:\n│ Mine"), "{text}");
    assert_eq!(e.jira(KEY).await.title, "Theirs");
    assert_eq!(e.stages(), [EditStage::Writing]);

    // Somebody writes once more before the yes, which was for the other title.
    e.elsewhere(|input| input.title = "Theirs again".into())
        .await;
    let answer = e.ask(send(&page, true)).await;
    assert!(
        matches!(answer, StoryAnswer::NeedsConfirmation(_)),
        "{answer:?}"
    );

    assert_eq!(e.ask(send(&page, true)).await, done("Saved PAY-157."));
    let story = e.jira(KEY).await;
    assert_eq!((&*story.title, story.points), ("Mine", Some(13.0)));
}

#[tokio::test(start_paused = true)]
async fn a_picture_only_goes_after_a_yes() {
    let e = editor().await;
    let mut page = e.open_key("PAY-142").await;
    let picture = "retry-flow.png";
    assert!(page.input.text.contains(picture), "{}", page.input.text);
    page.input.text = "Only this".into();
    let StoryAnswer::NeedsConfirmation(text) = e.send(&page).await else {
        panic!("a question")
    };
    assert!(text.contains(picture), "{text}");
    assert_eq!(e.ask(send(&page, true)).await, done("Saved PAY-142."));
    assert!(!e.open_key("PAY-142").await.input.text.contains(picture));
}

#[tokio::test(start_paused = true)]
async fn a_text_that_cannot_be_shown_locks_only_itself() {
    let e = editor().await;
    let mut page = e.open_key("PAY-148").await;
    let edit = page.edit.clone().expect("an edit");
    assert!(edit.locked["description"].contains("browser"), "{edit:?}");
    assert!(edit.locked.contains_key("priority"));
    assert!(!edit.locked.contains_key(TITLE));
    page.input.title = "New title".into();
    page.input.text = "This would destroy it".into();
    let page = followed(&page, e.send(&page).await);
    assert_eq!(e.count("edit PAY-148: summary"), 1);
    // The form takes no text there, but if one comes, it isn't lost either.
    assert_eq!(page.input.text, "This would destroy it");
    assert_eq!(page.edit.expect("an edit").held_back, ["description"]);
}

#[tokio::test(start_paused = true)]
async fn nothing_new_sends_nothing() {
    let e = editor().await;
    let page = e.open().await;
    assert_eq!(e.stages(), []);
    let answer = e.send(&page).await;
    assert_eq!(answer, done("Nothing was changed, so nothing was sent."));
    assert_eq!((e.count("edit"), e.on_disk().len()), (0, 0));

    let page = e.titled("  ").await;
    assert_eq!(
        e.send(&page).await,
        not_sent(&page, "The story needs a title.")
    );
    let page = e.titled(&"x".repeat(256)).await;
    let why = "Jira takes at most 255 characters for a title.";
    let StoryAnswer::NotSent { why: said, .. } = e.send(&page).await else {
        panic!("not sent")
    };
    assert_eq!((said.as_str(), e.count("edit")), (why, 0));
}

#[tokio::test(start_paused = true)]
async fn a_disk_that_fails_stops_the_change_before_jira_gets_it() {
    let e = editor().await;
    let page = e.titled("Refunds").await;
    let folder = e.break_disk();
    let StoryAnswer::NotSent { why, .. } = e.send(&page).await else {
        panic!("not sent")
    };
    assert!(why.starts_with("Could not save the change"), "{why}");
    assert_eq!(e.count("edit"), 0);
    std::fs::remove_file(folder).expect("whole again");
    assert_eq!(e.send(&page).await, done("Saved PAY-157."));
}

#[tokio::test(start_paused = true)]
async fn throwing_away_a_change_leaves_jira_alone() {
    let e = editor().await;
    let page = e.titled("Refunds").await;
    e.ask(keep(&page)).await;
    let request = |seen| crate::domain::StoryRequest::Drop {
        id: page.id,
        seen: Some(seen),
        known: None,
        texts: Vec::new(),
    };
    let answer = e.ask(request(vec![Uuid::from_u128(1)])).await;
    assert!(matches!(answer, StoryAnswer::Failed(_)), "{answer:?}");
    assert_eq!(e.ask(request(vec![page.version])).await, done(""));
    assert_eq!(
        (e.stages(), e.on_disk().len(), e.count("edit")),
        (vec![], 0, 0)
    );
}

#[tokio::test(start_paused = true)]
async fn another_account_never_sees_the_change() {
    let e = editor().await;
    let page = e.titled("Refunds").await;
    e.ask(keep(&page)).await;
    let other = Some(crate::domain::JiraAccount {
        site: "other.example".into(),
        email: "x@example.com".into(),
        board: 1,
    });
    let answer = e.t.engine.story(e.t.me, other, send(&page, false)).await;
    assert!(matches!(answer, StoryAnswer::NotSent { .. }), "{answer:?}");
    assert_eq!(e.count("edit"), 0);
}

fn key_of(story: &crate::domain::UnsavedEdit) -> &StoryKey {
    &story.key
}

#[tokio::test(start_paused = true)]
async fn each_story_with_a_change_is_told_once() {
    let e = editor().await;
    let page = e.titled("Refunds").await;
    e.ask(keep(&page)).await;
    let mut other = e.open_key("PAY-160").await;
    other.input.title = "Other".into();
    e.ask(keep(&other)).await;
    let edits = e.t.now().edits.clone();
    let keys: Vec<_> = edits.iter().map(|edit| key_of(edit).0.as_str()).collect();
    assert_eq!(keys, [KEY, "PAY-160"]);
}
