//! Texts that were in the user's editor when the window was closed.

use super::*;
use crate::domain::KnownText;
use crate::story_draft::{EditedText, EditorFile};

/// The user saves this text in their editor.
pub fn edit(w: &Writer, page: &StoryPage, text: &str) -> EditorFile {
    let store = drafts(&w.t.dir);
    let about = EditedText {
        draft: page.id,
        account: None,
        edits: None,
        field: None,
        input: page.input.clone(),
    };
    let file = store
        .editing()
        .lend(&about, &page.input.text)
        .expect("a file");
    std::fs::write(file.path(), text).expect("written");
    file
}

pub fn left(w: &Writer) -> usize {
    drafts(&w.t.dir).editing().left().texts.len()
}

/// A new window comes.
async fn connect(w: &Writer) {
    w.t.engine.gather_texts().await;
    w.t.engine.saved().await;
}

async fn found(w: &Writer, page: &StoryPage) -> Option<String> {
    let window = Window::open(w, page.id).await;
    window.page.found.map(|found| found.text)
}

#[tokio::test(start_paused = true)]
async fn a_text_from_a_closed_window_is_offered_until_it_is_in_the_draft() {
    let w = writer().await;
    let page = w.written(None).await;
    w.ask(keep(&page)).await;
    let file = edit(&w, &page, "From the editor");
    // Its window still lives.
    connect(&w).await;
    assert_eq!(found(&w, &page).await, None);
    let id = file.id;
    drop(file);

    connect(&w).await;
    assert_eq!(found(&w, &page).await.as_deref(), Some("From the editor"));
    // Nobody said yes yet.
    assert_eq!(found(&w, &page).await.as_deref(), Some("From the editor"));
    assert_eq!(w.texts(), ["Customers ask for it."]);

    let mut window = Window::open(&w, page.id).await;
    window.page.input.text = "From the editor".into();
    let typing = Typing {
        edited: vec![KnownText::of(id, "From the editor")],
        ..window.typing()
    };
    let request = StoryRequest::Keep {
        id: page.id,
        typing,
        input: window.page.input.clone(),
    };
    w.ask(request).await;
    assert_eq!((left(&w), w.texts()), (0, vec!["From the editor".into()]));
    assert_eq!(found(&w, &page).await, None);
}

#[tokio::test(start_paused = true)]
async fn a_text_without_a_draft_becomes_one() {
    let w = writer().await;
    // Nothing was kept so far.
    let page = w.written(None).await;
    drop(edit(&w, &page, "From the editor"));
    connect(&w).await;
    assert_eq!((left(&w), w.texts()), (0, vec!["From the editor".into()]));
    assert_eq!(w.stages(), [UnsavedStage::Writing]);
    assert_eq!(w.on_disk()[0].title, TITLE);

    // The same after a crash of everything.
    let w = writer().await;
    let page = w.written(None).await;
    drop(edit(&w, &page, "From the editor"));
    let w = w.restarted().await;
    assert_eq!((left(&w), w.texts()), (0, vec!["From the editor".into()]));
}

/// Its window closed, and what was typed there is still on its way to the disk.
#[tokio::test(start_paused = true)]
async fn a_text_whose_draft_is_being_saved_makes_no_second_one() {
    let w = writer().await;
    let page = w.written(None).await;
    drop(edit(&w, &page, "From the editor"));
    let turn = {
        let mut state = w.t.engine.lock();
        let entry = state.new_stories.find(page.id, None);
        entry.expect("a draft").turn.clone()
    };
    let saving = turn.lock_owned().await;
    connect(&w).await;
    assert_eq!((left(&w), w.texts()), (1, vec![]));
    drop(saving);

    w.ask(keep(&page)).await;
    connect(&w).await;

    assert_eq!(w.texts(), ["Customers ask for it."]);
    assert_eq!(found(&w, &page).await.as_deref(), Some("From the editor"));
}

#[tokio::test(start_paused = true)]
async fn a_text_outlives_the_end_of_its_story_but_not_the_users_no() {
    let w = writer().await;
    let page = w.written(None).await;
    w.ask(keep(&page)).await;
    drop(edit(&w, &page, "From the editor"));
    // Another window sends the story without it.
    assert_eq!(w.send(&page).await, done("Created PAY-201."));
    assert_eq!((left(&w), w.texts()), (0, vec!["From the editor".into()]));

    let w = writer().await;
    let page = w.written(None).await;
    w.ask(keep(&page)).await;
    drop(edit(&w, &page, "From the editor"));
    let (_, yes) = would_lose(w.ask(drop_it(page.id)).await);
    w.ask(yes).await;
    connect(&w).await;
    assert_eq!((left(&w), w.on_disk()), (0, vec![]));
}

#[tokio::test(start_paused = true)]
async fn what_nobody_can_read_is_named_and_stays() {
    let w = writer().await;
    let page = w.written(None).await;
    w.ask(keep(&page)).await;
    let file = edit(&w, &page, "");
    std::fs::write(file.path(), [0xff]).expect("written");
    let path = file.path().to_path_buf();
    drop(file);

    connect(&w).await;
    connect(&w).await;

    let problems = w.t.now().problems.clone();
    let named = problems.iter().filter(|x| x.contains("an editor saved"));
    assert_eq!(named.count(), 1, "{problems:?}");
    assert!(path.exists());
}

/// The editor has a window of its own and was used after ours was closed.
#[tokio::test(start_paused = true)]
async fn a_text_that_an_editor_saved_too_late_is_named() {
    let w = writer().await;
    let page = w.written(None).await;
    w.ask(keep(&page)).await;
    let file = edit(&w, &page, "From the editor");
    let path = file.path().to_path_buf();
    // cruisectl was done with it.
    drafts(&w.t.dir)
        .editing()
        .remove(KnownText::of(file.id, "From the editor"));
    drop(file);
    std::fs::write(&path, "Much more").expect("saved again");

    connect(&w).await;
    let problems = || w.t.now().problems.clone();
    let text = format!(
        "cruisectl couldn't take over what an editor saved for a story. It's in {}.",
        path.display()
    );
    assert!(problems().contains(&text), "{:?}", problems());
    assert!(path.exists());

    std::fs::remove_file(&path).expect("removed by the user");
    connect(&w).await;
    assert!(!problems().contains(&text));
}

/// Its draft appears without a word, so the reason has to last.
#[tokio::test(start_paused = true)]
async fn the_reason_for_a_moved_text_outlives_the_engine() {
    let w = writer().await;
    let page = w.written(None).await;
    w.ask(keep(&page)).await;
    drop(edit(&w, &page, "From the editor"));
    w.send(&page).await;
    let w = w.restarted().await;
    let id = w.unsaved()[0].id;

    let mut window = Window::open(&w, id).await;

    let text = "PAY-201 was created from this story already.";
    assert_eq!(window.page.notes, [text]);
    let answer = w.ask(window.send(false, true)).await;
    assert_eq!(answer, StoryAnswer::NeedsAgreement(vec![text.into()]));
    assert_eq!(w.count("create"), 1);
    assert_eq!(
        w.ask(window.send(true, true)).await,
        done("Created PAY-202.")
    );
}

#[tokio::test(start_paused = true)]
async fn a_text_becomes_one_draft_even_if_the_disk_fails() {
    let w = writer().await;
    let page = w.written(None).await;
    let file = edit(&w, &page, "From the editor");
    let (id, folder) = (file.id, file.path().parent().expect("a folder"));
    let folder = folder.with_file_name("drafts");
    drop(file);
    // Nothing can be saved there.
    std::fs::remove_dir_all(&folder).ok();
    std::fs::write(&folder, "").expect("in the way");

    connect(&w).await;
    connect(&w).await;

    assert_eq!((w.unsaved().len(), left(&w)), (1, 1));
    let problems = w.t.now().problems.clone();
    let text = "A text from your editor isn't saved as a draft yet:";
    let told = problems.iter().filter(|x| x.starts_with(text));
    assert_eq!(told.count(), 1, "{problems:?}");

    std::fs::remove_file(&folder).expect("removed");
    connect(&w).await;
    assert_eq!((left(&w), w.texts()), (0, vec!["From the editor".into()]));
    assert_eq!(w.unsaved()[0].id, id);
    assert!(w.t.now().problems.iter().all(|x| !x.starts_with(text)));
}

/// It ended after the draft was saved and before the file was gone.
#[tokio::test(start_paused = true)]
async fn a_crash_between_the_draft_and_its_file_makes_no_second_draft() {
    let w = writer().await;
    let page = w.written(None).await;
    let file = edit(&w, &page, "From the editor");
    let (id, path) = (file.id, file.path().to_path_buf());
    let about = path.with_extension("json");
    let copies = [&path, &about].map(|path| std::fs::read(path).expect("read"));
    drop(file);
    connect(&w).await;
    assert_eq!((left(&w), w.texts().len()), (0, 1));

    for (path, copy) in [&path, &about].into_iter().zip(copies) {
        std::fs::write(path, copy).expect("written");
    }
    let w = w.restarted().await;

    assert_eq!((left(&w), w.texts()), (0, vec!["From the editor".into()]));
    assert_eq!(w.unsaved()[0].id, id);
}

/// The terminal is closed before anything was written in the editor.
#[tokio::test(start_paused = true)]
async fn an_editor_in_which_nothing_was_written_leaves_no_story() {
    let w = writer().await;
    let page = w.page(None).await;
    drop(edit(&w, &page, &page.input.text));
    connect(&w).await;
    assert_eq!((left(&w), w.unsaved().len()), (0, 0));

    // The title was typed in the form, which was never saved.
    let page = w.written(None).await;
    drop(edit(&w, &page, &page.input.text));
    connect(&w).await;
    assert_eq!((left(&w), w.unsaved().len()), (0, 1));
    assert_eq!(w.on_disk()[0].title, TITLE);
}

/// Then the file of the editor is the only one that has the text.
#[tokio::test(start_paused = true)]
async fn a_text_stays_until_the_disk_has_its_story() {
    let w = writer().await;
    let mut page = w.written(None).await;
    w.ask(keep(&page)).await;
    let folder = paths(&w.t.dir).data_dir.join("drafts");
    let away = folder.with_extension("away");
    std::fs::rename(&folder, &away).expect("moved");
    std::fs::write(&folder, "no folder").expect("written");
    drop(edit(&w, &page, "Long words"));
    page.input.text = "Long words".into();
    let answer = w.ask(keep(&page)).await;
    assert!(matches!(answer, StoryAnswer::NotSent { .. }), "{answer:?}");
    connect(&w).await;
    assert_eq!(left(&w), 1);

    std::fs::remove_file(&folder).expect("removed");
    std::fs::rename(&away, &folder).expect("moved back");
    w.ask(keep(&page)).await;
    connect(&w).await;
    assert_eq!((left(&w), w.texts()), (0, vec!["Long words".into()]));
}

/// The editor has a window of its own, and the disk didn't take its first text.
#[tokio::test(start_paused = true)]
async fn what_an_editor_saves_after_its_text_became_a_story_is_offered() {
    let w = writer().await;
    let page = w.written(None).await;
    let file = edit(&w, &page, "One");
    let (id, path) = (file.id, file.path().to_path_buf());
    drop(file);
    let folder = paths(&w.t.dir).data_dir.join("drafts");
    std::fs::remove_dir_all(&folder).ok();
    std::fs::write(&folder, "").expect("in the way");
    connect(&w).await;
    std::fs::write(&path, "One and two").expect("written");
    std::fs::remove_file(&folder).expect("removed");

    connect(&w).await;

    assert_eq!((left(&w), w.unsaved()[0].id), (1, id));
    let found = Window::open(&w, id).await.page.found.expect("a text");
    assert_eq!(found.text, "One and two");
}

/// The first text couldn't be saved as a draft, so the file is still there.
#[tokio::test(start_paused = true)]
async fn the_older_words_of_a_story_do_not_come_back() {
    for is_sent in [true, false] {
        let w = writer().await;
        let page = w.written(None).await;
        let file = edit(&w, &page, "One");
        let id = file.id;
        drop(file);
        let folder = paths(&w.t.dir).data_dir.join("drafts");
        std::fs::remove_dir_all(&folder).ok();
        std::fs::write(&folder, "").expect("in the way");
        connect(&w).await;
        let mut window = Window::open(&w, id).await;
        window.page.input.text = "One and two".into();
        w.ask(window.keep()).await;
        connect(&w).await;
        assert_eq!(left(&w), 1, "the disk has neither");
        std::fs::remove_file(&folder).expect("removed");
        let answer = w.ask(window.keep()).await;
        assert!(matches!(answer, StoryAnswer::Kept { .. }), "{answer:?}");

        assert_eq!(Window::open(&w, id).await.page.found, None);
        if is_sent {
            let answer = w.ask(window.send(false, true)).await;
            assert_eq!(answer, done("Created PAY-201."));
        } else {
            let mut answer = w.ask(drop_it(id)).await;
            if let StoryAnswer::WouldLose { question, yes } = answer {
                assert!(!question.contains("in your editor"), "{question}");
                answer = w.ask(*yes).await;
            }
            assert_eq!(answer, done(""));
        }

        connect(&w).await;
        assert_eq!((w.texts(), left(&w)), (vec![], 0));
    }
}

/// The editor has a window of its own, and the story went to Jira without its last
/// words.
#[tokio::test(start_paused = true)]
async fn what_an_editor_saves_after_its_text_became_a_story_outlives_that() {
    let w = writer().await;
    let page = w.written(None).await;
    let file = edit(&w, &page, "One");
    let (id, path) = (file.id, file.path().to_path_buf());
    drop(file);
    let folder = paths(&w.t.dir).data_dir.join("drafts");
    std::fs::remove_dir_all(&folder).ok();
    std::fs::write(&folder, "").expect("in the way");
    connect(&w).await;
    std::fs::write(&path, "One and two").expect("written");
    std::fs::remove_file(&folder).expect("removed");
    connect(&w).await;
    let mut window = Window::open(&w, id).await;

    let answer = w.ask(window.send(false, true)).await;

    assert_eq!(answer, done("Created PAY-201."));
    assert_eq!((left(&w), w.texts()), (0, vec!["One and two".into()]));
    let mut window = Window::open(&w, w.unsaved()[0].id).await;
    let text = "PAY-201 was created from this story already.";
    assert_eq!(window.page.notes, [text]);
    let answer = w.ask(window.send(true, true)).await;
    assert_eq!(answer, done("Created PAY-202."));
    connect(&w).await;
    assert_eq!((left(&w), w.texts()), (0, vec![]));
}
