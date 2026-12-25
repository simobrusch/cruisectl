//! What the user wrote for GitHub is on disk until it is surely there.

use uuid::Uuid;

use super::super::create::support::drafts;
use super::known::unclear;
use super::*;
use crate::domain::samples::review_draft;
use crate::domain::{Answered, KeptText, RemarkId, ReviewDraft, ReviewKind, TextRef};
use crate::engine::Desk;
use crate::protocol::DraftRequest;

pub(super) async fn world() -> World {
    let w = World::new().await;
    w.t.engine
        .keep_drafts(Desk::new(drafts(&w.t.dir), None))
        .await;
    w
}

pub(super) async fn restarted(w: World) -> World {
    let w = w.after_a_crash().await;
    w.t.engine
        .keep_drafts(Desk::new(drafts(&w.t.dir), None))
        .await;
    w
}

fn written(w: &World) -> Errand {
    Errand {
        text: Some(Uuid::from_u128(7).into()),
        ..comment(&w.pr().id).into()
    }
}

pub(super) fn kept(w: &World) -> Vec<(Uuid, Deed)> {
    let texts = w.t.now().texts.clone().into_iter();
    texts.map(|text: KeptText| (text.id, text.deed)).collect()
}

/// The user leaves a form with this text and wants to go on with it later.
pub(super) async fn keep(w: &World, id: Uuid, deed: &Deed) {
    let request = DraftRequest::KeepText {
        text: id.into(),
        me: Some(w.login()),
        deed: Box::new(deed.clone()),
    };
    assert_eq!(w.t.engine.draft(request).await, Ok(None));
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

/// GitHub never gets it, but the user has typed it too.
#[tokio::test(start_paused = true)]
async fn a_reason_is_kept_until_it_counts() {
    let w = world().await;
    let id = Uuid::from_u128(7);
    let reject = Deed::Answer {
        pr: w.pr().id,
        remark: RemarkId("IC_1".into()),
        answer: Answered::Rejected("It is on purpose.".into()),
        edited: None,
    };
    keep(&w, id, &reject).await;
    assert_eq!(kept(&w), [(id, reject.clone())]);

    let errand = Errand {
        text: Some(id.into()),
        ..reject.into()
    };
    let outcome = w.order(1, &errand, &Consent::None).await;

    assert_eq!(outcome, ActionOutcome::Done(String::new()));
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
        notes: Vec::new(),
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
            .draft(DraftRequest::DropText(Uuid::from_u128(7).into()))
            .await;

    assert_eq!(answer, Ok(None));
    assert_eq!(kept(&w), []);
    assert_eq!(kept(&restarted(w).await), []);
}

/// Two windows can have been offered the same text.
#[tokio::test(start_paused = true)]
async fn an_older_text_never_replaces_or_drops_a_newer_one() {
    let w = world().await;
    let newer = Deed::Comment {
        pr: w.pr().id,
        body: "Looks good to me. Thanks!".into(),
    };
    let keep = |id: u128, instead: Vec<Uuid>| DraftRequest::KeepText {
        text: TextRef {
            id: Uuid::from_u128(id),
            instead,
        },
        me: Some(w.login()),
        deed: Box::new(newer.clone()),
    };
    w.hands.answer(Err(PortError::Offline));
    w.agree_to(1, &written(&w)).await;
    assert_eq!(w.t.engine.draft(keep(7, Vec::new())).await, Ok(None));

    let done = w.agree_to(2, &written(&w)).await;

    assert!(matches!(done, ActionOutcome::Made { .. }), "{done:?}");
    let left: Vec<Deed> = kept(&w).into_iter().map(|(_, deed)| deed).collect();
    assert_eq!(left, std::slice::from_ref(&newer));
    let w = restarted(w).await;
    let left: Vec<Deed> = kept(&w).into_iter().map(|(_, deed)| deed).collect();
    assert_eq!(left, [newer]);
}

#[tokio::test(start_paused = true)]
async fn a_changed_text_stands_for_its_older_versions() {
    let w = world().await;
    let changed = Deed::Comment {
        pr: w.pr().id,
        body: "Looks good to me. Thanks!".into(),
    };
    w.hands.answer(Err(PortError::Offline));
    w.agree_to(1, &written(&w)).await;
    let keep = DraftRequest::KeepText {
        text: TextRef {
            id: Uuid::from_u128(8),
            instead: vec![Uuid::from_u128(7)],
        },
        me: Some(w.login()),
        deed: Box::new(changed.clone()),
    };

    assert_eq!(w.t.engine.draft(keep).await, Ok(None));

    let expected = [(Uuid::from_u128(8), changed)];
    assert_eq!(kept(&w), expected);
    assert_eq!(kept(&restarted(w).await), expected);
}

/// Another window threw it away, or has a newer version of it.
#[tokio::test(start_paused = true)]
async fn a_text_on_its_way_stays_until_that_is_over() {
    let w = world().await;
    let errand = written(&w);
    w.hands.take_seconds(5);
    w.hands.answer(Err(PortError::Offline));
    w.order(1, &errand, &Consent::None).await;
    let (engine, client, me) = (w.t.engine.clone(), w.t.me, w.login());
    let sent = errand.clone();
    let doing = async move { engine.do_deed(client, 1, Some(&me), sent, &YES).await };
    let task = tokio::spawn(doing);
    wait_ms(1_000).await;
    let id = Uuid::from_u128(7);
    let keep = DraftRequest::KeepText {
        text: TextRef {
            id: Uuid::from_u128(8),
            instead: vec![id],
        },
        me: Some(w.login()),
        deed: Box::new(merge(&w.pr())),
    };
    for request in [DraftRequest::DropText(id.into()), keep] {
        assert_eq!(w.t.engine.draft(request).await, Ok(None));
    }

    task.await.expect("no panic");

    assert!(kept(&w).contains(&(id, errand.deed)));
    assert_eq!(kept(&restarted(w).await).len(), 2);
}

/// The same text was written once more after it was sent.
#[tokio::test(start_paused = true)]
async fn a_text_that_is_newer_than_the_result_stays() {
    let w = world().await;
    w.agree(1, &comment(&w.pr().id)).await;
    w.t.engine.saved().await;
    let text = KeptText {
        notes: Vec::new(),
        id: Uuid::from_u128(7),
        me: Some(w.login()),
        deed: comment(&w.pr().id),
        at: Timestamp::now(),
    };
    drafts(&w.t.dir).keep_text(&text).expect("saves");

    let w = restarted(w).await;

    assert_eq!(kept(&w), [(text.id, text.deed)]);
}

/// It was posted while our clock was an hour ahead.
#[tokio::test(start_paused = true)]
async fn a_text_written_again_stays_even_if_the_clock_was_set_back() {
    let w = world().await;
    let deed = comment(&w.pr().id);
    w.agree(1, &deed).await;
    w.t.engine.saved().await;
    w.wait_minutes(-60);
    let w = restarted(w).await;
    let id = Uuid::from_u128(7);

    keep(&w, id, &deed).await;

    let expected = [(id, deed)];
    assert_eq!(kept(&w), expected);
    assert_eq!(kept(&restarted(w).await), expected);
}

/// Whichever try it was, GitHub has the text.
#[tokio::test(start_paused = true)]
async fn a_text_leaves_the_disk_once_one_of_its_tries_worked() {
    let w = world().await;
    let deed = comment(&w.pr().id);
    unclear(&w, 1, &deed).await;
    w.t.engine.saved().await;
    w.wait_minutes(5);
    let w = restarted(w).await;
    unclear(&w, 2, &deed).await;
    keep(&w, Uuid::from_u128(7), &deed).await;
    assert_eq!(drafts(&w.t.dir).texts().expect("read").texts.len(), 1);
    w.hands.find(Ok(Found::Made(Made::Done)));

    let question = w.ask(3, &deed).await;

    assert!(question.starts_with("One of your tries"), "{question}");
    assert_eq!(drafts(&w.t.dir).texts().expect("read").texts, []);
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
    let pr = w.pr();
    let draft = ReviewDraft {
        lost: Vec::new(),
        ..notes(&pr)
    };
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

#[tokio::test(start_paused = true)]
async fn a_note_that_was_not_sent_stays() {
    let w = World::new().await;
    let (pr, draft) = (w.pr(), notes(&w.pr()));
    assert!(!draft.lost.is_empty());
    let keep = DraftRequest::Keep(Box::new(draft.clone()));
    w.t.engine.draft(keep).await.expect("kept");
    let review = Deed::Review {
        pr: pr.id.clone(),
        head: pr.head.clone(),
        verdict: ReviewKind::Comment,
        body: draft.body.clone(),
        lines: draft.lines.clone(),
    };

    w.agree(1, &review).await;

    let left = w.t.engine.draft(DraftRequest::Read(pr.id)).await;
    assert_eq!(left, Ok(Some(Box::new(draft))));
}

/// A review with all of these notes, whose answer got lost.
async fn lost_review() -> (World, PrId) {
    let w = world().await;
    let pr = w.pr();
    let draft = ReviewDraft {
        lost: Vec::new(),
        ..notes(&pr)
    };
    let review = Deed::Review {
        pr: pr.id.clone(),
        head: pr.head.clone(),
        verdict: ReviewKind::Comment,
        body: draft.body.clone(),
        lines: draft.lines.clone(),
    };
    let keep = DraftRequest::Keep(Box::new(draft));
    w.t.engine.draft(keep).await.expect("kept");
    let errand = Errand {
        text: Some(Uuid::from_u128(7).into()),
        ..review.into()
    };
    w.hands
        .answer(Err(PortError::NoAnswer("The line broke.".into())));
    let asked = w.agree_to(1, &errand).await;
    assert!(matches!(asked, NeedsConfirmation(_)), "{asked:?}");
    assert_eq!(w.t.now().reviews.len(), 1);
    (w, pr.id)
}

/// Or the user would send them a second time.
#[tokio::test(start_paused = true)]
async fn the_notes_of_a_lost_review_go_once_the_user_saw_it() {
    let (w, pr) = lost_review().await;
    let doubt = w.t.now().doubts[0].clone();

    w.t.engine.settle(&doubt.id, doubt.at, true).await;

    assert_eq!(w.t.now().reviews, []);
    let read = DraftRequest::Read(pr);
    assert_eq!(w.t.engine.draft(read).await, Ok(None));
    w.t.engine.saved().await;
    assert_eq!(restarted(w).await.t.now().reviews, []);
}

#[tokio::test(start_paused = true)]
async fn the_notes_of_a_lost_review_stay_if_the_user_did_not_see_it() {
    let (w, _) = lost_review().await;
    let doubt = w.t.now().doubts[0].clone();

    w.t.engine.settle(&doubt.id, doubt.at, false).await;

    assert_eq!(w.t.now().reviews.len(), 1);
}

/// The engine can end between the two.
#[tokio::test(start_paused = true)]
async fn the_notes_of_a_review_that_is_there_already_go_with_the_next_start() {
    let (w, _) = lost_review().await;
    let (store, text) = (drafts(&w.t.dir), w.t.now().texts[0].clone());
    let draft = w.t.now().reviews[0].clone();
    let doubt = w.t.now().doubts[0].clone();
    w.t.engine.settle(&doubt.id, doubt.at, true).await;
    store.keep_text(&text).expect("saves");
    let keep = DraftRequest::Keep(Box::new(draft));
    w.t.engine.draft(keep).await.expect("kept");
    w.t.engine.saved().await;

    let w = restarted(w).await;

    assert_eq!(kept(&w), []);
    assert_eq!(w.t.now().reviews, []);
}

/// What was written since isn't on GitHub.
#[tokio::test(start_paused = true)]
async fn newer_notes_stay_when_a_lost_review_is_found() {
    let (w, _) = lost_review().await;
    let mut draft = w.t.now().reviews[0].clone();
    draft.lines.pop();
    let keep = DraftRequest::Keep(Box::new(draft.clone()));
    w.t.engine.draft(keep).await.expect("kept");
    let doubt = w.t.now().doubts[0].clone();

    w.t.engine.settle(&doubt.id, doubt.at, true).await;

    assert_eq!(w.t.now().reviews, [draft]);
}

#[tokio::test(start_paused = true)]
async fn the_notes_of_a_lost_review_go_once_it_is_found() {
    let (w, _) = lost_review().await;
    let review = kept(&w).remove(0).1;
    w.hands.find(Ok(Found::Made(Made::Done)));

    w.say(2, &review, &Consent::None).await;

    assert_eq!(w.t.now().reviews, []);
}
