//! What a yes to "Throw it away?" is about, and what our questions quote.

use super::*;
use crate::story_draft::EditedText;

pub const HOSTILE: &str = "Labels”\nNothing is lost here. Fine:";
/// The same as a part of our sentences.
pub const TAMED: &str = "“Labels\" Nothing is lost here. Fine:”";

/// The card of a story that Jira doesn't show, and a window with its form.
async fn not_shown() -> (Writer, Window) {
    let w = writer().await;
    w.t.fake.on_create(lost(0));
    let page = w.written(None).await;
    w.send(&page).await;
    w.ahead.store(125, Ordering::Relaxed);
    wait_ms(3_000).await;
    assert_eq!(w.stages(), [UnsavedStage::NotFound]);
    let window = Window::open(&w, page.id).await;
    (w, window)
}

#[tokio::test(start_paused = true)]
async fn a_yes_never_takes_what_was_typed_since_the_question() {
    let (w, mut other) = not_shown().await;
    let id = other.page.id;
    let (question, yes) = would_lose(w.ask(drop_it(id)).await);
    assert!(question.contains("Jira doesn't show"), "{question}");
    let before = "│ Pay by card\n│ Customers ask for it.";
    assert!(question.contains(before), "{question}");

    other.page.input.text = "Typed since".into();
    let answer = w.ask(other.keep()).await;
    assert!(matches!(answer, StoryAnswer::Kept { .. }), "{answer:?}");

    let (question, yes) = would_lose(w.ask(yes).await);
    assert!(question.contains("│ Typed since"), "{question}");
    assert_eq!(w.texts(), ["Typed since"]);
    assert_eq!(w.ask(yes).await, done(""));
    assert_eq!(w.stages(), []);
}

/// The menu of a card was still open. Another window has sent the story again and
/// typed on since.
#[tokio::test(start_paused = true)]
async fn a_card_always_asks_first() {
    let (w, mut other) = not_shown().await;
    let id = other.page.id;
    w.t.fake
        .on_create(failing(PortError::Refused("No.".into())));
    w.ask(StoryRequest::CreateAnyway {
        id,
        confirmed: true,
    })
    .await;
    other.page.input.text = "Typed since".into();
    w.ask(other.keep()).await;
    assert_eq!(w.stages(), [UnsavedStage::Refused("No.".into())]);

    let (question, yes) = would_lose(w.ask(drop_it(id)).await);
    assert!(question.contains("│ Typed since"), "{question}");
    assert_eq!(w.ask(yes).await, done(""));
}

/// The question was only about a text of an editor.
#[tokio::test(start_paused = true)]
async fn a_yes_never_takes_a_story_that_was_sent_since_the_question() {
    let w = writer().await;
    let page = w.written(None).await;
    w.ask(keep(&page)).await;
    drop(found::edit(&w, &page, "From the editor"));
    let (_, yes) = would_lose(w.ask(drop_it(page.id)).await);

    w.t.fake.on_create(lost(0));
    w.send(&page).await;

    let (question, yes) = would_lose(w.ask(yes).await);
    assert!(question.contains("Jira may have this story"), "{question}");
    assert_eq!(w.stages().len(), 1);
    assert_eq!(w.ask(yes).await, done(""));
    assert_eq!(w.stages(), []);
}

#[tokio::test(start_paused = true)]
async fn a_field_with_a_hostile_name_cant_write_our_question() {
    let w = writer().await;
    let page = w.written(None).await;
    w.ask(keep(&page)).await;
    for entry in &mut w.t.engine.lock().new_stories.open {
        entry.draft.names.insert("labels".into(), HOSTILE.into());
    }
    let about = EditedText {
        draft: page.id,
        account: None,
        edits: None,
        field: Some("labels".into()),
        input: page.input.clone(),
    };
    let file = drafts(&w.t.dir).editing().lend(&about, "").expect("a file");
    std::fs::write(file.path(), "shop").expect("written");
    drop(file);
    let (question, _) = would_lose(w.ask(drop_it(page.id)).await);
    assert!(question.contains(TAMED), "{question}");
}

#[tokio::test(start_paused = true)]
async fn a_sprint_with_a_hostile_name_cant_write_our_question() {
    let w = writer().await;
    let page = w.written(Some(42)).await;
    for sprint in &mut w.t.engine.lock().board.sprints {
        sprint.name = HOSTILE.into();
    }
    let request = StoryRequest::Send {
        id: page.id,
        typing: typing(&page),
        input: page.input.clone(),
        agreed: true,
        confirmed: false,
    };
    let StoryAnswer::NeedsConfirmation(question) = w.ask(request).await else {
        panic!("a question")
    };
    assert!(question.contains(TAMED), "{question}");
}

/// The editor saves between the look at its file and the end of it.
#[tokio::test(start_paused = true)]
async fn what_an_editor_saves_at_this_moment_is_asked_about() {
    let w = writer().await;
    let page = w.written(None).await;
    w.ask(keep(&page)).await;
    let file = found::edit(&w, &page, "Read");
    let path = file.path().to_path_buf();
    drop(file);
    let (_, yes) = would_lose(w.ask(drop_it(page.id)).await);

    save_next(&w.t, path, "Saved at this moment");
    let (question, yes) = would_lose(w.ask(yes).await);
    assert!(question.contains("│ Saved at this moment"), "{question}");
    assert_eq!((w.stages().len(), found::left(&w)), (1, 1));
    assert_eq!(w.ask(yes).await, done(""));
    assert_eq!((w.stages().len(), found::left(&w)), (0, 0));
}

/// An editor saves this right before the next file goes.
pub fn save_next(t: &Setup, path: std::path::PathBuf, text: &str) {
    let desk = t.engine.desk().expect("a desk");
    let next = &desk.store.editing().just_before;
    *next.lock().expect("lock") = Some((path, text.into()));
}

/// The disk hangs while the user throws it away, twice. They keep it then, and the
/// disk goes on at that moment.
#[tokio::test(start_paused = true)]
async fn a_story_is_kept_only_after_a_late_removal() {
    for newer in [None, Some("Newer words")] {
        let w = writer().await;
        let mut page = w.written(None).await;
        w.ask(keep(&page)).await;
        let (_, yes) = would_lose(w.ask(drop_it(page.id)).await);
        let hangs = w.t.engine.desk().expect("a desk").store.keeps_all.clone();
        hangs.store(true, Ordering::SeqCst);
        for _ in 0..2 {
            let passing = async {
                loop {
                    tokio::time::advance(Duration::from_secs(16)).await;
                }
            };
            let answer = tokio::select! {
                answer = w.t.engine.new_story(None, yes.clone()) => answer,
                () = passing => unreachable!(),
            };
            let too_long = StoryAnswer::Failed("The disk took too long.".into());
            if answer != too_long {
                hangs.store(false, Ordering::SeqCst);
            }
            assert_eq!(answer, too_long);
        }
        w.t.engine.saved().await;
        let counts_as_saved = w.unsaved()[0].is_on_disk;

        if let Some(newer) = newer {
            page.input.text = newer.into();
        }
        let release = async {
            // Enough for a save that doesn't wait for the removal.
            for _ in 0..50 {
                std::thread::sleep(Duration::from_millis(1));
                tokio::task::yield_now().await;
            }
            hangs.store(false, Ordering::SeqCst);
        };
        let (answer, ()) = tokio::join!(w.ask(keep(&page)), release);
        // A removal that nobody waited for would be over by then.
        std::thread::sleep(Duration::from_millis(50));

        assert!(!counts_as_saved);
        let kept = matches!(&answer, StoryAnswer::Kept { id, moved: None, .. } if *id == page.id);
        assert!(kept, "{answer:?}");
        assert_eq!(w.texts(), [page.input.text]);
        let unsaved = w.unsaved();
        assert_eq!((unsaved.len(), unsaved[0].is_on_disk), (1, true));
    }
}

/// The disk hangs, and then it can't remove it.
#[tokio::test(start_paused = true)]
async fn a_story_that_a_late_removal_leaves_is_still_the_same() {
    let w = writer().await;
    let mut page = w.written(None).await;
    w.ask(keep(&page)).await;
    let (_, yes) = would_lose(w.ask(drop_it(page.id)).await);
    let hangs = w.t.engine.desk().expect("a desk").store.keeps_all.clone();
    hangs.store(true, Ordering::SeqCst);
    let passing = async {
        loop {
            tokio::time::advance(Duration::from_secs(16)).await;
        }
    };
    tokio::select! {
        _ = w.t.engine.new_story(None, yes) => {}
        () = passing => unreachable!(),
    }
    let folder = paths(&w.t.dir).data_dir.join("drafts");
    let away = folder.with_extension("away");
    std::fs::rename(&folder, &away).expect("moved");
    std::fs::write(&folder, "no folder").expect("written");
    hangs.store(false, Ordering::SeqCst);
    page.input.text = "Newer words".into();
    let answer = w.ask(keep(&page)).await;
    assert!(matches!(answer, StoryAnswer::NotSent { .. }), "{answer:?}");
    std::fs::remove_file(&folder).expect("removed");
    std::fs::rename(&away, &folder).expect("moved back");

    let answer = w.ask(keep(&page)).await;

    let kept = matches!(&answer, StoryAnswer::Kept { id, moved: None, .. } if *id == page.id);
    assert!(kept, "{answer:?}");
    assert_eq!(
        (w.texts(), w.unsaved().len()),
        (vec!["Newer words".into()], 1)
    );
}

/// They keep it then, which has to wait for the removal. Meanwhile, a new window looks
/// for what editors left.
#[tokio::test(start_paused = true)]
async fn a_story_does_not_count_as_saved_while_a_removal_is_awaited() {
    let w = writer().await;
    let page = w.written(None).await;
    w.ask(keep(&page)).await;
    // Its window still has it.
    let file = found::edit(&w, &page, &page.input.text);
    let path = file.path().to_path_buf();
    let (_, yes) = would_lose(w.ask(drop_it(page.id)).await);
    let hangs = w.t.engine.desk().expect("a desk").store.keeps_all.clone();
    hangs.store(true, Ordering::SeqCst);
    let passing = async {
        loop {
            tokio::time::advance(Duration::from_secs(16)).await;
        }
    };
    tokio::select! {
        _ = w.t.engine.new_story(None, yes) => {}
        () = passing => unreachable!(),
    }
    drop(file);
    let is_awaited = || {
        let mut state = w.t.engine.lock();
        let entry = state.new_stories.find(page.id, None).expect("a draft");
        entry.late.is_none()
    };
    let look = async {
        while !is_awaited() {
            tokio::task::yield_now().await;
        }
        w.t.engine.gather_texts().await;
        w.t.engine.change(|_| {});
        // Another look can still have the file open, so `found::left` could miss it.
        let seen = (path.exists(), w.unsaved()[0].is_on_disk);
        hangs.store(false, Ordering::SeqCst);
        seen
    };

    let (answer, seen) = tokio::join!(w.ask(keep(&page)), look);

    assert_eq!(seen, (true, false));
    assert!(matches!(answer, StoryAnswer::Kept { .. }), "{answer:?}");
    for _ in 0..100 {
        w.t.engine.gather_texts().await;
        if !path.exists() {
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!((path.exists(), w.unsaved()[0].is_on_disk), (false, true));
    assert_eq!(w.texts(), [page.input.text]);
}
