//! Edits that are found again, read and taken back only when it is right.

use super::real::office;
use super::*;
use crate::domain::{ESTIMATE, StoryPage, StoryRequest};
use crate::engine::core::tests::create::support::{drafts, would_lose};
use crate::engine::core::tests::create::thrown::{HOSTILE, TAMED};
use crate::story_draft::EditedText;

#[tokio::test(start_paused = true)]
async fn an_older_change_is_never_taken_back_for_a_newer_one() {
    let e = editor().await;
    let page = e.titled("First").await;
    e.send(&page).await;
    e.t.fake.on_edit(lost(1));
    e.t.fake.on_find(failing(PortError::Offline));
    let mut page = e.open().await;
    page.input.estimate = Some(13.0);
    e.send(&page).await;

    let early = e.t.undo().await;
    assert!(matches!(early, Failed(_)), "{early:?}");
    e.t.fake.on_edit(Reply::default());
    e.t.fake.on_find(Reply::default());
    e.t.engine.sync().await;
    wait_ms(5000).await;
    let late = e.t.undo().await;
    assert!(matches!(late, Failed(_)), "{late:?}");
    assert_eq!(e.jira(KEY).await.title, "First");
}

#[tokio::test(start_paused = true)]
async fn a_second_undo_waits_for_the_first_one() {
    let e = editor().await;
    let old = e.jira(KEY).await;
    let page = e.titled("First").await;
    e.send(&page).await;
    let mut page = e.open().await;
    page.input.estimate = Some(13.0);
    e.send(&page).await;
    e.t.fake.on_edit(after(5));
    let first = e.t.start(e.t.latest_undo()).await;
    assert_eq!(e.t.undo().await, busy(KEY));
    assert!(matches!(first.await.expect("no panic"), Done(_)));
    assert!(matches!(e.t.undo().await, Done(_)));
    let now = e.jira(KEY).await;
    assert_eq!((now.title, now.points), (old.title, old.points));
}

#[tokio::test(start_paused = true)]
async fn an_undo_belongs_to_the_account_of_its_change() {
    let e = editor().await;
    let page = e.titled("Mine").await;
    e.send(&page).await;
    e.t.fake.on_edit(Reply {
        delay: Duration::from_secs(5),
        ..failing(PortError::NotSent("Not now.".into()))
    });
    let undo = e.t.start(e.t.latest_undo()).await;
    let other = crate::domain::JiraAccount {
        site: "other.example".into(),
        email: "x@example.com".into(),
        board: 1,
    };
    e.t.engine
        .change(|state| state.change_account(Some(other), false));
    undo.await.expect("no panic");
    e.t.fake.on_edit(Reply::default());
    assert_eq!(e.t.undo().await, failed(NOTHING_TO_UNDO));
    assert_eq!(e.jira(KEY).await.title, "Mine");
}

/// Two windows have the same edit, and the title changes after each look.
#[tokio::test(start_paused = true)]
async fn a_yes_is_only_about_what_its_window_has_shown() {
    let e = editor().await;
    let page = e.titled("Mine").await;
    e.ask(keep(&page)).await;
    let (first, second) = (e.t.me, Uuid::new_v4());
    let ask = async |client, confirmed| {
        let engine = &e.t.engine;
        engine.story(client, None, send(&page, confirmed)).await
    };
    e.elsewhere(|input| input.title = "Theirs 1".into()).await;
    let one = ask(first, false).await;
    assert!(format!("{one:?}").contains("Theirs 1"), "{one:?}");
    e.elsewhere(|input| input.title = "Theirs 2".into()).await;
    let two = ask(second, false).await;
    assert!(format!("{two:?}").contains("Theirs 2"), "{two:?}");

    let yes = ask(first, true).await;
    assert!(
        matches!(&yes, StoryAnswer::NeedsConfirmation(text) if text.contains("Theirs 2")),
        "{yes:?}"
    );
    assert_eq!(e.jira(KEY).await.title, "Theirs 2");
    assert_eq!(ask(first, true).await, done("Saved PAY-157."));
}

#[tokio::test(start_paused = true)]
async fn an_unclear_change_can_be_read() {
    let e = editor().await;
    e.t.fake.on_edit(lost(1));
    e.t.fake.on_find(failing(PortError::Offline));
    let mut page = e.titled("Mine").await;
    page.input.text = "My long text".into();
    e.send(&page).await;
    let page = e.open().await;
    assert_eq!(page.input.text, "My long text");
    assert!(page.notes[0].contains("unclear"), "{:?}", page.notes);

    let drop = StoryRequest::Drop {
        id: page.id,
        seen: Some(vec![page.version]),
        known: None,
        texts: Vec::new(),
    };
    let StoryAnswer::Failed(why) = e.ask(drop).await else {
        panic!("it was thrown away")
    };
    assert!(!why.contains("on its way"), "{why}");
}

#[tokio::test(start_paused = true)]
async fn a_story_with_another_key_still_has_the_change() {
    let o = office(&["One"]).await;
    let mut page = o.open().await;
    page.input.text = "Mine".into();
    o.ask(keep(&page)).await;
    o.server.edit(|data| data.issue(1).key = "OPS-5".into());
    o.e.t.engine.sync().await;
    let page = o.e.open_key("OPS-5").await;
    assert_eq!(page.input.text, "Mine");
    assert_eq!(o.ask(send(&page, false)).await, done("Saved OPS-5."));
    assert_eq!(o.texts(), ["Mine"]);
}

#[tokio::test(start_paused = true)]
async fn lines_of_others_stand_behind_a_bar() {
    let e = editor().await;
    let mut page = e.titled("Mine").await;
    page.input.estimate = Some(13.0);
    let forged = "Theirs\n\nYours:\n\nMine\n\nReplace it? With no, nothing happens.";
    page.input.text = "Mine".into();
    e.elsewhere(|input| input.text = forged.into()).await;
    let StoryAnswer::NeedsConfirmation(text) = e.send(&page).await else {
        panic!("nobody was asked")
    };
    let foreign: Vec<&str> = text
        .lines()
        .filter(|x| x.contains("nothing happens"))
        .collect();
    assert!(!foreign.is_empty(), "{text}");
    assert!(foreign.iter().all(|line| line.starts_with("│ ")), "{text}");
    assert!(!page.edit.expect("an edit").locked.contains_key(ESTIMATE));
}

#[tokio::test(start_paused = true)]
async fn throwing_away_after_a_lost_answer_says_that_it_can_still_arrive() {
    let e = editor().await;
    e.t.fake.on_edit(lost(0));
    let page = e.titled("Mine").await;
    e.send(&page).await;
    let page = e.open().await;
    let drop = StoryRequest::Drop {
        id: page.id,
        seen: Some(vec![page.version]),
        known: None,
        texts: Vec::new(),
    };
    let answer = e.ask(drop).await;
    assert!(
        matches!(&answer, StoryAnswer::Done(text) if text.contains("can still arrive")),
        "{answer:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn the_warning_stays_however_much_is_typed() {
    for is_restarted in [false, true] {
        let e = editor().await;
        e.t.fake.on_edit(lost(0));
        let page = e.titled("Mine").await;
        e.send(&page).await;
        let mut page = e.open().await;
        page.input.title = "Mine!".into();
        e.ask(keep(&page)).await;
        let e = if is_restarted { e.restarted().await } else { e };
        let page = e.open().await;
        let drop = StoryRequest::Drop {
            id: page.id,
            seen: Some(vec![page.version]),
            known: None,
            texts: Vec::new(),
        };
        let answer = format!("{:?}", e.ask(drop).await);
        assert!(answer.contains("can still arrive"), "{answer}");
    }
}

/// This user wants the change gone, so the warning matters most here.
#[tokio::test(start_paused = true)]
async fn the_warning_stays_when_the_old_text_is_back() {
    let typed_back = async || {
        let e = editor().await;
        e.t.fake.on_edit(lost(0));
        let page = e.titled("Mine").await;
        let old = e.jira(KEY).await.title;
        e.send(&page).await;
        let mut page = e.open().await;
        page.input.title = old;
        (e, page)
    };
    let (e, page) = typed_back().await;
    let answer = format!("{:?}", e.send(&page).await);
    assert!(answer.contains("can still arrive"), "{answer}");

    let (e, page) = typed_back().await;
    e.ask(keep(&page)).await;
    let e = e.restarted().await;
    let page = e.open().await;
    let answer = format!("{:?}", e.ask(throw_away(&page)).await);
    assert!(answer.contains("can still arrive"), "{answer}");
}

/// Nothing else in the form would say why the story still counts as changed.
#[tokio::test(start_paused = true)]
async fn an_edit_with_only_the_warning_says_it() {
    let e = editor().await;
    let is_warned = |page: &StoryPage| {
        let mut notes = page.notes.iter();
        notes.any(|note| {
            note == "An older change can still arrive in Jira, or has by now. Look there first."
        })
    };
    e.t.fake.on_edit(lost(0));
    let page = e.titled("Mine").await;
    assert!(!is_warned(&page), "{:?}", page.notes);
    let old = e.jira(KEY).await.title;
    e.send(&page).await;
    let mut page = e.open().await;
    page.input.title = old;
    e.ask(keep(&page)).await;
    let page = e.open().await;
    assert!(is_warned(&page), "{:?}", page.notes);
    assert!(page.edit.expect("an edit").may_arrive);
}

/// Only the change that was sent can arrive.
#[tokio::test(start_paused = true)]
async fn a_copy_for_another_window_has_no_warning_of_its_own() {
    let e = editor().await;
    e.t.fake.on_edit(lost(0));
    let page = e.titled("Mine").await;
    e.send(&page).await;
    let [mut one, mut two] = [e.open().await, e.open().await];
    one.input.title = "One".into();
    two.input.title = "Two".into();
    let kept = |page: &StoryPage| {
        let mut typing = typing(page);
        typing.now = uuid::Uuid::new_v4();
        StoryRequest::Keep {
            id: page.id,
            typing,
            input: page.input.clone(),
        }
    };
    e.ask(kept(&one)).await;
    let StoryAnswer::Kept { id, moved, .. } = e.ask(kept(&two)).await else {
        panic!("kept")
    };
    assert!(id != one.id && moved.is_some());
    let edits = e.on_disk();
    let copy = edits.iter().find(|edit| edit.id == id).expect("a copy");
    let first = edits.iter().find(|edit| edit.id == one.id).expect("there");
    assert_eq!((copy.may_arrive, first.may_arrive), (false, true));
}

/// Another window types on while the question is open.
#[tokio::test(start_paused = true)]
async fn a_yes_never_takes_a_change_that_was_typed_since_the_question() {
    let e = editor().await;
    let page = e.titled("Mine").await;
    e.ask(keep(&page)).await;
    e.left_in_editor(&page, "From the editor");
    let page = e.open().await;
    let (_, yes) = would_lose(e.ask(throw_away(&page)).await);
    let mut typing = typing(&page);
    typing.now = uuid::Uuid::new_v4();
    let mut input = page.input.clone();
    input.title = "Typed since".into();
    e.ask(StoryRequest::Keep {
        id: page.id,
        typing,
        input,
    })
    .await;
    let answer = e.ask(yes).await;
    assert!(matches!(answer, StoryAnswer::Failed(_)), "{answer:?}");
    assert_eq!(e.on_disk()[0].input.title, "Typed since");
}

#[tokio::test(start_paused = true)]
async fn fields_with_hostile_names_cant_write_our_questions() {
    let e = editor().await;
    let mut page = e.open().await;
    for entry in &mut e.t.engine.lock().edits.open {
        for field in &mut entry.edit.story.fields {
            field.name = HOSTILE.into();
        }
    }
    let epic = |key: &str| ("parent".to_string(), serde_json::json!({ "key": key }));
    page.input.fields.extend([epic("PAY-101")]);
    e.elsewhere(|input| {
        input.fields.extend([epic("PAY-102")]);
    })
    .await;
    let StoryAnswer::NeedsConfirmation(question) = e.send(&page).await else {
        panic!("a question")
    };
    assert!(question.contains(TAMED), "{question}");

    let about = EditedText {
        draft: page.id,
        account: None,
        edits: Some(key(KEY)),
        field: Some("parent".into()),
        input: page.input.clone(),
    };
    let store = drafts(&e.t.dir);
    let file = store.editing().lend(&about, "").expect("a file");
    std::fs::write(file.path(), "9").expect("written");
    drop(file);
    let (question, _) = would_lose(e.ask(throw_away(&page)).await);
    assert!(question.contains(TAMED), "{question}");
}
