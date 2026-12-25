//! Notes stay on this computer until they went out with a review. Then they go, each of
//! them, whatever has changed since.

use uuid::Uuid;

use super::super::create::support::paths;
use super::texts::{kept, restarted, world};
use super::*;
use crate::domain::samples::review_draft;
use crate::domain::{LineRemark, ReviewDraft, ReviewKind, Sha, TextRef};
use crate::protocol::DraftRequest;

const ANOTHER_ON_ITS_WAY: &str = "Another review of this is on its way. Wait for its end.";
const CHANGED: &str = "Your notes have changed since. Close this and open it again.";

fn note(line: u32, body: &str) -> LineRemark {
    LineRemark {
        id: Uuid::nil(),
        line,
        body: body.into(),
        ..review_draft().lines[0].clone()
    }
}

async fn change(
    w: &World,
    was: Option<&LineRemark>,
    now: Option<&LineRemark>,
) -> Result<Option<ReviewDraft>, String> {
    let request = DraftRequest::Note {
        pr: w.pr().id,
        head: w.pr().head,
        was: was.cloned().map(Box::new),
        now: now.cloned().map(Box::new),
    };
    let answer = w.t.engine.draft(request).await?;
    Ok(answer.map(|draft| *draft))
}

async fn write(w: &World, line: u32, body: &str) -> LineRemark {
    let draft = change(w, None, Some(&note(line, body))).await;
    let draft = draft.expect("saves").expect("a draft");
    draft.lines.last().expect("the new one").clone()
}

async fn read(w: &World) -> Option<ReviewDraft> {
    let answer = w.t.engine.draft(DraftRequest::Read(w.pr().id)).await;
    answer.expect("reads").map(|draft| *draft)
}

/// The notes on lines and those without one.
async fn left(w: &World) -> (Vec<String>, Vec<String>) {
    let texts = |notes: &[LineRemark]| notes.iter().map(|note| note.body.clone()).collect();
    let draft = read(w).await;
    draft.map_or_else(Default::default, |draft| {
        (texts(&draft.lines), texts(&draft.lost))
    })
}

fn texts(all: &[&str]) -> Vec<String> {
    all.iter().map(ToString::to_string).collect()
}

/// What a form does after new commits: it finds out where the notes belong now.
async fn move_to(w: &World, change: impl Fn(&mut ReviewDraft)) {
    let was = read(w).await.expect("a draft");
    let mut now = was.clone();
    change(&mut now);
    let (was, now) = (Box::new(was), Box::new(now));
    let answer = w.t.engine.draft(DraftRequest::Move { was, now }).await;
    answer.expect("saves");
}

fn review(w: &World, body: &str, lines: &[LineRemark]) -> Errand {
    let pr = w.pr();
    Errand {
        text: Some(Uuid::from_u128(7).into()),
        ..Deed::Review {
            pr: pr.id,
            head: pr.head,
            verdict: ReviewKind::Comment,
            body: body.into(),
            lines: lines.to_vec(),
        }
        .into()
    }
}

fn question(asked: ActionOutcome) -> String {
    match asked {
        NeedsConfirmation(question) => question,
        other => panic!("{other:?}"),
    }
}

/// The user agrees to the errand, and it is on its way for five seconds.
async fn on_its_way(w: &World, errand: &Errand) -> JoinHandle<ActionOutcome> {
    w.hands.take_seconds(5);
    let asked = w.order(1, errand, &Consent::None).await;
    assert!(matches!(asked, NeedsConfirmation(_)), "{asked:?}");
    let (engine, client, me) = (w.t.engine.clone(), w.t.me, w.login());
    let errand = errand.clone();
    let doing = async move { engine.do_deed(client, 1, Some(&me), errand, &YES).await };
    let task = tokio::spawn(doing);
    wait_ms(1_000).await;
    task
}

/// Two notes and a review with both, whose answer got lost.
async fn lost_review() -> (World, Vec<LineRemark>) {
    let w = world().await;
    let notes = vec![write(&w, 5, "One").await, write(&w, 9, "Two").await];
    w.hands.answer(Err(lost()));
    let asked = w.agree_to(1, &review(&w, "First", &notes)).await;
    assert!(matches!(asked, NeedsConfirmation(_)), "{asked:?}");
    assert_eq!(left(&w).await.0, texts(&["One", "Two"]));
    (w, notes)
}

async fn settle(w: &World, is_there: bool) {
    let doubt = w.t.now().doubts[0].clone();
    w.t.engine.settle(&doubt.id, doubt.at, is_there).await;
}

#[tokio::test(start_paused = true)]
async fn notes_stay_on_this_computer() {
    let w = World::new().await;
    assert_eq!(read(&w).await, None);
    let first = write(&w, 5, "One").await;
    let second = write(&w, 9, "Two").await;
    assert_ne!(first.id, second.id);

    let w = w.after_a_crash().await;
    let lines = vec![first.clone(), second.clone()];
    assert_eq!(read(&w).await.expect("a draft").lines, lines);
    let other = note(5, "Another word");
    change(&w, Some(&first), Some(&other)).await.expect("saves");
    let known = read(&w).await.expect("a draft").lines;
    let expected = LineRemark {
        id: first.id,
        ..other
    };
    assert_eq!(known, [expected, second.clone()]);

    for note in known {
        change(&w, Some(&note), None).await.expect("saves");
    }
    assert_eq!(read(&w.after_a_crash().await).await, None);
}

#[tokio::test(start_paused = true)]
async fn notes_that_cannot_be_saved_are_not_called_kept() {
    let w = World::new().await;
    run_sql(&w.t, "ALTER TABLE review_drafts RENAME TO away");

    let answer = change(&w, None, Some(&note(5, "One"))).await;

    assert!(answer.is_err(), "{answer:?}");
}

/// Both forms were opened while there were no notes.
#[tokio::test(start_paused = true)]
async fn two_windows_never_overwrite_the_notes_of_each_other() {
    let w = world().await;
    let first = write(&w, 5, "Window 1").await;
    write(&w, 9, "Window 2").await;
    assert_eq!(left(&w).await.0, texts(&["Window 1", "Window 2"]));

    // One window changes a note that the other one still has as it was.
    let newer = note(5, "Newer");
    change(&w, Some(&first), Some(&newer)).await.expect("saves");
    let refused = change(&w, Some(&first), None).await;
    let expected = "Another window has changed this note. Close this and open it again.";
    assert_eq!(refused, Err(expected.into()));
    let unchanged = change(&w, Some(&first), Some(&first)).await;
    assert_eq!(unchanged, Err(expected.into()));
    let mine = note(5, "Mine");
    change(&w, Some(&first), Some(&mine)).await.expect("saves");
    let all = texts(&["Newer", "Window 2", "Mine"]);
    assert_eq!(left(&w).await.0, all);
}

#[tokio::test(start_paused = true)]
async fn a_note_is_never_put_beside_those_of_another_commit() {
    let w = world().await;
    write(&w, 5, "One").await;
    let request = DraftRequest::Note {
        pr: w.pr().id,
        head: Sha("0ld".into()),
        was: None,
        now: Some(Box::new(note(9, "Two"))),
    };

    let answer = w.t.engine.draft(request).await;

    assert!(answer.is_err(), "{answer:?}");
    assert_eq!(left(&w).await.0, texts(&["One"]));
}

/// The window has found the new places of notes that another one has changed since.
#[tokio::test(start_paused = true)]
async fn notes_move_only_if_they_are_as_the_window_had_them() {
    let w = world().await;
    let was = Box::new(write(&w, 5, "One").await);
    let was = Box::new(ReviewDraft {
        lines: vec![*was],
        ..read(&w).await.expect("a draft")
    });
    write(&w, 9, "Two").await;
    let now = Box::new(ReviewDraft {
        head: Sha("b2".into()),
        lost: was.lines.clone(),
        lines: Vec::new(),
        ..*was.clone()
    });

    let answer = w.t.engine.draft(DraftRequest::Move { was, now }).await;

    let answer = answer.expect("the notes").expect("a draft");
    assert_eq!((answer.head, answer.lines.len()), (w.pr().head, 2));
    assert_eq!(left(&w).await.0, texts(&["One", "Two"]));
}

#[tokio::test(start_paused = true)]
async fn the_notes_of_a_review_go_once_it_was_sent() {
    let w = world().await;
    let one = write(&w, 5, "One").await;
    // An approval from elsewhere has none of them.
    let approval = Deed::Review {
        pr: w.pr().id,
        head: w.pr().head,
        verdict: ReviewKind::Approve,
        body: String::new(),
        lines: Vec::new(),
    };
    w.agree(1, &approval).await;
    assert_eq!(left(&w).await.0, texts(&["One"]));

    w.agree_to(2, &review(&w, "Text", &[one])).await;

    assert_eq!(read(&w).await, None);
}

/// New, changed, or moved by new commits: only what went out goes.
#[tokio::test(start_paused = true)]
async fn what_changed_while_a_review_was_on_its_way_stays() {
    let w = world().await;
    let mut notes = Vec::new();
    for (line, body) in [(5, "Sent"), (9, "Will change"), (12, "Will lose its line")] {
        notes.push(write(&w, line, body).await);
    }
    let task = on_its_way(&w, &review(&w, "First", &notes)).await;
    write(&w, 900, "New").await;
    let changed = note(9, "Changed");
    let answer = change(&w, Some(&notes[1]), Some(&changed)).await;
    answer.expect("saves");
    move_to(&w, |draft| {
        draft.head = Sha("b2".into());
        draft.lines[0].line = 70;
        let lost = draft.lines.remove(2);
        draft.lost.push(lost);
    })
    .await;

    let outcome = task.await.expect("no panic");

    assert!(matches!(outcome, ActionOutcome::Made { .. }), "{outcome:?}");
    let expected = (texts(&["Changed", "New"]), Vec::new());
    assert_eq!(left(&w).await, expected);
    w.t.engine.saved().await;
    assert_eq!(left(&restarted(w).await).await, expected);
}

/// It was open since before the review went out.
#[tokio::test(start_paused = true)]
async fn the_form_of_a_note_never_brings_sent_ones_back() {
    let w = world().await;
    let one = write(&w, 5, "One").await;
    let review = review(&w, "First", std::slice::from_ref(&one));
    w.agree_to(1, &review).await;

    // It would go out a second time, and nobody can take it back from here.
    let sent = "This note went out with your review. Change or delete it on GitHub.";
    let refused = change(&w, Some(&one), Some(&one)).await;
    assert_eq!(refused, Err(sent.into()));
    let refused = change(&w, Some(&one), None).await;
    assert_eq!(refused, Err(sent.into()));
    assert_eq!(read(&w).await, None);

    // What the user wrote in place of the sent one is new.
    let two = note(5, "Two");
    change(&w, Some(&one), Some(&two)).await.expect("saves");
    assert_eq!(left(&w).await.0, texts(&["Two"]));
    let two = read(&w).await.expect("a draft").lines.remove(0);
    // It goes out once too, and the engine still knows it after a restart.
    w.agree_to(2, &self::review(&w, "Second", std::slice::from_ref(&two)))
        .await;
    w.t.engine.saved().await;
    let w = restarted(w).await;
    for note in [one, two] {
        let refused = change(&w, Some(&note), Some(&note)).await;
        assert_eq!(refused, Err(sent.into()));
    }
    assert_eq!(read(&w).await, None);
}

/// The same text would go out a second time, with the next review.
#[tokio::test(start_paused = true)]
async fn a_note_that_is_changed_back_to_what_went_out_goes() {
    // The user changes it while the review is on its way, or after that.
    for is_late in [false, true] {
        let w = world().await;
        let one = write(&w, 5, "One").await;
        let task = on_its_way(&w, &review(&w, "First", std::slice::from_ref(&one))).await;
        if is_late {
            wait_ms(9_000).await;
        }
        let two = note(5, "Two");
        change(&w, Some(&one), Some(&two)).await.expect("saves");
        task.await.expect("no panic");
        assert_eq!(left(&w).await.0, texts(&["Two"]));

        let two = read(&w).await.expect("a draft").lines.remove(0);
        change(&w, Some(&two), Some(&one)).await.expect("saves");

        assert_eq!(read(&w).await, None, "late: {is_late}");
    }
}

/// It is the same one, so it goes once the review is there.
#[tokio::test(start_paused = true)]
async fn a_note_that_is_deleted_and_saved_again_goes_out_once() {
    let w = world().await;
    let one = write(&w, 5, "One").await;
    let task = on_its_way(&w, &review(&w, "First", std::slice::from_ref(&one))).await;
    change(&w, Some(&one), None).await.expect("deleted");
    change(&w, Some(&one), Some(&one)).await.expect("saves");

    task.await.expect("no panic");

    assert_eq!(read(&w).await, None);
}

/// One ID for both would make them one note.
#[tokio::test(start_paused = true)]
async fn two_windows_with_a_sent_note_write_two_new_ones() {
    let w = world().await;
    let one = write(&w, 5, "One").await;
    w.agree_to(1, &review(&w, "First", std::slice::from_ref(&one)))
        .await;

    for text in ["Two", "Three"] {
        let new = note(5, text);
        change(&w, Some(&one), Some(&new)).await.expect("saves");
    }

    let lines = read(&w).await.expect("a draft").lines;
    assert_eq!(left(&w).await.0, texts(&["Two", "Three"]));
    assert_ne!(lines[0].id, lines[1].id);
}

/// Another window still has the text that went out later.
#[tokio::test(start_paused = true)]
async fn a_sent_text_never_comes_back_from_an_older_window() {
    let w = world().await;
    let one = write(&w, 5, "One").await;
    w.agree_to(1, &review(&w, "First", std::slice::from_ref(&one)))
        .await;
    let two = note(5, "Two");
    change(&w, Some(&one), Some(&two)).await.expect("saves");
    let two = read(&w).await.expect("a draft").lines.remove(0);
    w.agree_to(2, &review(&w, "Second", std::slice::from_ref(&two)))
        .await;

    change(&w, Some(&two), Some(&one)).await.expect("saves");

    assert_eq!(read(&w).await, None);
}

/// Then the user still wants it here.
#[tokio::test(start_paused = true)]
async fn a_note_that_another_window_has_deleted_can_be_saved_again() {
    let w = world().await;
    let one = write(&w, 5, "One").await;
    change(&w, Some(&one), None).await.expect("deleted");
    let again = change(&w, Some(&one), None).await;
    again.expect("nothing to take out");

    change(&w, Some(&one), Some(&one)).await.expect("saves");

    assert_eq!(left(&w).await.0, texts(&["One"]));
}

/// Until the review is surely there, its notes can still change here.
#[tokio::test(start_paused = true)]
async fn a_note_of_a_review_in_doubt_can_be_saved_as_it_is() {
    let (w, notes) = lost_review().await;

    change(&w, Some(&notes[0]), Some(&notes[0]))
        .await
        .expect("saves");

    assert_eq!(left(&w).await.0, texts(&["One", "Two"]));
    settle(&w, true).await;
    assert_eq!(read(&w).await, None);
}

/// The text of the review has the words of the note, but not on the disk.
#[tokio::test(start_paused = true)]
async fn a_note_stays_if_the_disk_does_not_take_the_text() {
    let (w, _, errand) = with_lost_note().await;
    // A file is where the folder for the texts has to be.
    let folder = paths(&w.t.dir).data_dir.join("drafts/github");
    std::fs::create_dir_all(folder.parent().expect("a parent")).expect("a folder");
    std::fs::write(&folder, "").expect("a file");
    let keep = DraftRequest::KeepText {
        text: errand.text.expect("a name"),
        me: Some(w.login()),
        deed: Box::new(errand.deed),
    };

    let _ = w.t.engine.draft(keep).await;

    assert_eq!(left(&w).await.1, texts(&["One"]));
    let w = restarted(w).await;
    assert_eq!(kept(&w), []);
    assert_eq!(left(&w).await.1, texts(&["One"]));
}

#[tokio::test(start_paused = true)]
async fn no_second_review_goes_out_while_one_is_on_its_way() {
    let w = world().await;
    let notes = [write(&w, 5, "One").await];
    let task = on_its_way(&w, &review(&w, "First", &notes)).await;

    let second = review(&w, "Second", &notes);
    for consent in [Consent::None, YES] {
        let refused = w.order(2, &second, &consent).await;
        assert_eq!(refused, ActionOutcome::Busy(ANOTHER_ON_ITS_WAY.into()));
    }

    task.await.expect("no panic");
    assert_eq!(w.hands.deeds().len(), 1);
    // Now they are on GitHub.
    let refused = w.order(3, &second, &Consent::None).await;
    let ActionOutcome::Failed(why) = refused else {
        panic!("{refused:?}");
    };
    assert!(why.contains(CHANGED), "{why}");
}

/// Another window has the notes as they were.
#[tokio::test(start_paused = true)]
async fn a_review_goes_out_only_with_the_notes_as_they_are_now() {
    let w = world().await;
    let one = write(&w, 5, "One").await;
    let errand = review(&w, "Text", std::slice::from_ref(&one));
    let asked = w.order(1, &errand, &Consent::None).await;
    assert!(matches!(asked, NeedsConfirmation(_)), "{asked:?}");
    let two = note(5, "Two");
    change(&w, Some(&one), Some(&two)).await.expect("saves");

    let refused = w.order(1, &errand, &YES).await;

    let ActionOutcome::Failed(why) = refused else {
        panic!("{refused:?}");
    };
    assert!(why.contains(CHANGED), "{why}");
    assert!(w.hands.deeds().is_empty());
}

const DOUBTFUL: &str = "Nobody knows whether your last review of this arrived. Look at it on \
    GitHub first.";

#[tokio::test(start_paused = true)]
async fn after_a_lost_review_every_other_one_says_so_first() {
    let (w, notes) = lost_review().await;
    for (request, errand) in [
        (2, review(&w, "Another word", &notes)),
        (3, review(&w, "First", &notes[..1])),
    ] {
        let asked = question(w.order(request, &errand, &Consent::None).await);
        assert!(asked.starts_with(DOUBTFUL), "{asked}");
    }

    let w = restarted(w).await;
    let errand = review(&w, "Another word", &notes);
    let asked = question(w.order(4, &errand, &Consent::None).await);
    assert!(asked.starts_with(DOUBTFUL), "{asked}");

    settle(&w, false).await;
    let asked = question(w.order(5, &errand, &Consent::None).await);
    assert!(!asked.contains("Nobody knows whether your"), "{asked}");
}

/// Or the user would send them a second time.
#[tokio::test(start_paused = true)]
async fn the_notes_of_a_lost_review_go_once_the_user_saw_it() {
    let (w, notes) = lost_review().await;
    write(&w, 900, "New").await;
    let changed = note(9, "Changed");
    let answer = change(&w, Some(&notes[1]), Some(&changed)).await;
    answer.expect("saves");
    // Its text is not needed to know which notes it had.
    let text = DraftRequest::DropText(Uuid::from_u128(7).into());
    w.t.engine.draft(text).await.expect("dropped");
    assert_eq!(kept(&w), []);

    settle(&w, true).await;

    assert_eq!(left(&w).await.0, texts(&["Changed", "New"]));
    w.t.engine.saved().await;
    let w = restarted(w).await;
    assert_eq!(left(&w).await.0, texts(&["Changed", "New"]));
}

#[tokio::test(start_paused = true)]
async fn the_notes_of_a_lost_review_stay_if_the_user_did_not_see_it() {
    let (w, _) = lost_review().await;

    settle(&w, false).await;

    assert_eq!(left(&w).await.0, texts(&["One", "Two"]));
}

#[tokio::test(start_paused = true)]
async fn the_notes_of_a_lost_review_go_once_it_is_found() {
    let (w, _) = lost_review().await;
    write(&w, 900, "New").await;
    let review = kept(&w).remove(0).1;
    w.hands.find(Ok(Found::Made(Made::Done)));

    w.say(2, &review, &Consent::None).await;

    assert_eq!(left(&w).await.0, texts(&["New"]));
}

/// The engine can end between the two.
#[tokio::test(start_paused = true)]
async fn the_notes_of_a_review_that_is_there_already_go_with_the_next_start() {
    let (w, _) = lost_review().await;
    write(&w, 900, "New").await;
    w.t.engine.saved().await;
    run_sql(
        &w.t,
        "CREATE TABLE before AS SELECT json FROM review_drafts",
    );
    settle(&w, true).await;
    w.t.engine.saved().await;
    let back = "UPDATE review_drafts SET json = (SELECT json FROM before)";
    run_sql(&w.t, back);

    let w = restarted(w).await;

    assert_eq!(left(&w).await.0, texts(&["New"]));
}

/// Or the user would find the same words at both places.
#[tokio::test(start_paused = true)]
async fn a_note_in_a_kept_text_goes_with_the_next_start() {
    let (w, _, errand) = with_lost_note().await;
    w.t.engine.saved().await;
    run_sql(&w.t, "CREATE TABLE before AS SELECT * FROM review_drafts");
    let keep = DraftRequest::KeepText {
        text: errand.text.expect("a name"),
        me: Some(w.login()),
        deed: Box::new(errand.deed),
    };
    w.t.engine.draft(keep).await.expect("kept");
    w.t.engine.saved().await;
    let back = "INSERT INTO review_drafts SELECT * FROM before";
    run_sql(&w.t, back);

    let w = restarted(w).await;

    assert_eq!(kept(&w).len(), 1);
    assert_eq!(read(&w).await, None);
}

/// They were written before notes had something that tells them apart.
#[tokio::test(start_paused = true)]
async fn older_notes_can_be_told_apart_too() {
    let w = world().await;
    write(&w, 5, "One").await;
    w.t.engine.saved().await;
    let old = "UPDATE review_drafts SET json = json_remove(json, '$.lines[0].id')";
    run_sql(&w.t, old);

    let w = restarted(w).await;

    let note = read(&w).await.expect("a draft").lines.remove(0);
    assert!(!note.id.is_nil());
    w.agree_to(1, &review(&w, "Text", &[note])).await;
    assert_eq!(read(&w).await, None);
}

/// A note without a line, whose words the user has put into the text.
async fn with_lost_note() -> (World, LineRemark, Errand) {
    let w = world().await;
    write(&w, 5, "One").await;
    move_to(&w, |draft| draft.lost = std::mem::take(&mut draft.lines)).await;
    let note = read(&w).await.expect("a draft").lost.remove(0);
    let errand = Errand {
        text: Some(TextRef {
            notes: vec![note.clone()],
            ..Uuid::from_u128(7).into()
        }),
        ..review(&w, "src/card.rs:5: One", &[])
    };
    (w, note, errand)
}

#[tokio::test(start_paused = true)]
async fn a_note_in_the_text_stays_until_the_text_is_kept() {
    let (w, _, errand) = with_lost_note().await;
    let asked = w.order(1, &errand, &Consent::None).await;
    assert!(matches!(asked, NeedsConfirmation(_)), "{asked:?}");
    assert_eq!(left(&w).await.1, texts(&["One"]));

    let keep = DraftRequest::KeepText {
        text: errand.text.clone().expect("a name"),
        me: Some(w.login()),
        deed: Box::new(errand.deed.clone()),
    };
    w.t.engine.draft(keep).await.expect("kept");
    assert_eq!(read(&w).await, None);

    // The text has it now, also if the user changes a word of that.
    let mut errand = errand;
    if let Some(text) = &mut errand.text {
        text.instead = vec![text.id];
        text.id = Uuid::from_u128(8);
    }
    if let Deed::Review { body, .. } = &mut errand.deed {
        body.push_str(" Please.");
    }
    let made = w.agree_to(2, &errand).await;
    assert!(matches!(made, ActionOutcome::Made { .. }), "{made:?}");
    assert_eq!(kept(&w), []);
}

/// Another window has sent it, or has it in its own text.
#[tokio::test(start_paused = true)]
async fn a_note_in_two_texts_goes_out_with_one() {
    let (w, _, first) = with_lost_note().await;
    let mut second = first.clone();
    if let Some(text) = &mut second.text {
        text.id = Uuid::from_u128(9);
    }
    if let Deed::Review { body, .. } = &mut second.deed {
        body.push_str(" Please.");
    }
    w.agree_to(1, &first).await;

    let refused = w.order(2, &second, &Consent::None).await;

    let ActionOutcome::Failed(why) = refused else {
        panic!("{refused:?}");
    };
    assert!(why.contains(CHANGED), "{why}");
}
