//! What the user wrote for GitHub is on disk until it is surely there.

use uuid::Uuid;

use super::super::create::support::drafts;
use super::*;
use crate::domain::samples::review_draft;
use crate::domain::{KeptText, ReviewDraft, ReviewKind};
use crate::engine::Desk;
use crate::protocol::DraftRequest;

async fn world() -> World {
    let w = World::new().await;
    w.t.engine
        .keep_drafts(Desk::new(drafts(&w.t.dir), None))
        .await;
    w
}

async fn restarted(w: World) -> World {
    let w = w.after_a_crash().await;
    w.t.engine
        .keep_drafts(Desk::new(drafts(&w.t.dir), None))
        .await;
    w
}

fn written(w: &World) -> Errand {
    Errand {
        text: Some(Uuid::from_u128(7)),
        ..comment(&w.pr().id).into()
    }
}

fn kept(w: &World) -> Vec<(Uuid, Deed)> {
    let texts = w.t.now().texts.clone().into_iter();
    texts.map(|text: KeptText| (text.id, text.deed)).collect()
}

#[tokio::test(start_paused = true)]
async fn a_text_is_on_disk_until_it_is_surely_sent() {
    let w = world().await;
    let errand = written(&w);
    w.hands.take_seconds(5);
    w.order(1, &errand, &Consent::None).await;
    assert_eq!(drafts(&w.t.dir).texts().expect("read").texts, []);
    let (engine, client, me) = (w.t.engine.clone(), w.t.me, w.login());
    let doing = async move { engine.do_deed(client, 1, Some(&me), errand, &YES).await };
    let task = tokio::spawn(doing);
    wait_ms(1_000).await;

    let saved = drafts(&w.t.dir).texts().expect("read").texts;
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].deed, comment(&w.pr().id));
    // Nobody is offered a text that is on its way.
    assert_eq!(kept(&w), []);

    let outcome = task.await.expect("no panic");
    assert!(matches!(outcome, ActionOutcome::Made { .. }), "{outcome:?}");
    assert_eq!(drafts(&w.t.dir).texts().expect("read").texts, []);
    assert_eq!(kept(&w), []);
}

#[tokio::test(start_paused = true)]
async fn a_text_that_was_not_sent_is_there_after_a_restart() {
    let w = world().await;
    let errand = written(&w);
    w.hands.answer(Err(PortError::Offline));
    let failed = w.agree_to(1, &errand).await;
    assert!(matches!(failed, Failed(_)), "{failed:?}");
    let expected = [(Uuid::from_u128(7), errand.deed.clone())];
    assert_eq!(kept(&w), expected);

    let w = restarted(w).await;
    assert_eq!(kept(&w), expected);

    // Another try has the same text, and then it is gone.
    let done = w.agree_to(2, &errand).await;
    assert!(matches!(done, ActionOutcome::Made { .. }), "{done:?}");
    assert_eq!(kept(&w), []);
    assert_eq!(kept(&restarted(w).await), []);
}

#[tokio::test(start_paused = true)]
async fn a_text_survives_a_crash_while_it_is_sent() {
    let w = world().await;
    let errand = written(&w);
    w.hands.take_seconds(10);
    w.order(1, &errand, &Consent::None).await;
    let (engine, client, me) = (w.t.engine.clone(), w.t.me, w.login());
    let deed = errand.clone();
    tokio::spawn(async move { engine.do_deed(client, 1, Some(&me), deed, &YES).await });
    wait_ms(1_000).await;

    let w = restarted(w).await;

    assert_eq!(kept(&w), [(Uuid::from_u128(7), errand.deed)]);
}

/// The engine can end between the two.
#[tokio::test(start_paused = true)]
async fn a_text_that_is_there_already_is_not_offered_again() {
    let w = world().await;
    let store = drafts(&w.t.dir);
    let text = KeptText {
        id: Uuid::from_u128(7),
        me: Some(w.login()),
        deed: comment(&w.pr().id),
        at: Timestamp::now(),
    };
    w.agree(1, &comment(&w.pr().id)).await;
    store.keep_text(&text).expect("saves");
    w.t.engine.saved().await;

    let w = restarted(w).await;

    assert_eq!(kept(&w), []);
    assert_eq!(store.texts().expect("read").texts, []);
}

#[tokio::test(start_paused = true)]
async fn the_user_can_throw_a_text_away() {
    let w = world().await;
    w.hands.answer(Err(PortError::Offline));
    w.agree_to(1, &written(&w)).await;

    let answer =
        w.t.engine
            .draft(DraftRequest::DropText(Uuid::from_u128(7)))
            .await;

    assert_eq!(answer, Ok(None));
    assert_eq!(kept(&w), []);
    assert_eq!(kept(&restarted(w).await), []);
}

/// The first notes of the demo, for this pull request.
fn notes(pr: &Pr) -> ReviewDraft {
    ReviewDraft {
        pr: pr.id.clone(),
        head: pr.head.clone(),
        ..review_draft()
    }
}

#[tokio::test(start_paused = true)]
async fn the_notes_of_a_review_stay_on_this_computer() {
    let w = World::new().await;
    let (pr, draft) = (w.pr(), notes(&w.pr()));
    let read = || DraftRequest::Read(pr.id.clone());
    assert_eq!(w.t.engine.draft(read()).await, Ok(None));

    let keep = DraftRequest::Keep(Box::new(draft.clone()));
    let kept = Ok(Some(Box::new(draft)));
    assert_eq!(w.t.engine.draft(keep).await, kept);

    let w = w.after_a_crash().await;
    assert_eq!(w.t.engine.draft(read()).await, kept);
    let drop = DraftRequest::Drop(pr.id.clone());
    assert_eq!(w.t.engine.draft(drop).await, Ok(None));
    let w = w.after_a_crash().await;
    assert_eq!(w.t.engine.draft(read()).await, Ok(None));
    assert!(w.hands.deeds().is_empty());
}

#[tokio::test(start_paused = true)]
async fn notes_that_cannot_be_saved_are_not_called_kept() {
    let w = World::new().await;
    run_sql(&w.t, "ALTER TABLE review_drafts RENAME TO away");
    let keep = DraftRequest::Keep(Box::new(notes(&w.pr())));

    let answer = w.t.engine.draft(keep).await;

    assert!(answer.is_err(), "{answer:?}");
}

#[tokio::test(start_paused = true)]
async fn the_notes_go_once_that_review_was_sent() {
    let w = World::new().await;
    let (pr, draft) = (w.pr(), notes(&w.pr()));
    let review = |lines: &[crate::domain::LineRemark]| Deed::Review {
        pr: pr.id.clone(),
        head: pr.head.clone(),
        verdict: ReviewKind::Comment,
        body: draft.body.clone(),
        lines: lines.to_vec(),
    };
    let keep = DraftRequest::Keep(Box::new(draft.clone()));
    w.t.engine.draft(keep).await.expect("kept");
    let read = || w.t.engine.draft(DraftRequest::Read(pr.id.clone()));

    // An approval from elsewhere has none of the notes.
    w.agree(1, &review(&[])).await;
    assert!(read().await.expect("read").is_some());

    w.agree(2, &review(&draft.lines)).await;
    assert_eq!(read().await, Ok(None));
}
