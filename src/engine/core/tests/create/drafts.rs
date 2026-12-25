//! What becomes of a text before it goes to Jira.

use super::*;

#[tokio::test(start_paused = true)]
async fn another_work_type_brings_its_template_but_never_over_a_text() {
    let w = writer().await;
    let page = w.page(None).await;
    let change = |input: &StoryInput, kind: &str| StoryRequest::Kind {
        id: page.id,
        typing: typing(&page),
        input: input.clone(),
        kind: kind.into(),
    };

    let StoryAnswer::Page(bug) = w.ask(change(&page.input, "Bug")).await else {
        panic!("a page")
    };
    assert_eq!((bug.id, &*bug.input.kind), (page.id, "Bug"));
    assert_ne!(bug.input.text, page.input.text);
    assert_eq!(bug.form.missing(&bug.input.fields), ["Priority"]);

    let mut typed = bug.input.clone();
    typed.text = "Mine".into();
    let StoryAnswer::Page(task) = w.ask(change(&typed, "Task")).await else {
        panic!("a page")
    };
    assert_eq!(task.input.text, "Mine");
    // A Task has no priority, but the value waits for the way back.
    let mut typed = bug.input.clone();
    typed
        .fields
        .insert("priority".into(), serde_json::json!({"id": "high"}));
    let StoryAnswer::Page(task) = w.ask(change(&typed, "Task")).await else {
        panic!("a page")
    };
    assert_eq!(task.input.fields["priority"]["id"], "high");
    let StoryAnswer::Page(bug) = w.ask(change(&task.input, "Bug")).await else {
        panic!("a page")
    };
    assert_eq!(bug.input.fields["priority"]["id"], "high");
    // Nothing was typed that is worth a file.
    assert_eq!(w.unsaved(), []);
}

#[tokio::test(start_paused = true)]
async fn a_draft_is_kept_and_can_be_thrown_away() {
    let w = writer().await;
    let page = w.written(None).await;

    let answer = w.ask(keep(&page)).await;
    assert!(matches!(answer, StoryAnswer::Kept { id, .. } if id == page.id));
    assert_eq!(w.stages(), [UnsavedStage::Writing]);
    assert_eq!(w.on_disk()[0].title, TITLE);

    assert_eq!(w.throw_away(page.id).await, done(""));
    assert_eq!(w.stages(), []);
    assert_eq!(w.on_disk(), []);
    let gone = w.ask(StoryRequest::Open { id: page.id }).await;
    assert!(matches!(gone, StoryAnswer::Failed(_)), "{gone:?}");
}

/// The disk has an older text of it.
#[tokio::test(start_paused = true)]
async fn a_draft_whose_last_words_are_only_in_memory_is_not_shown_as_on_disk() {
    let w = writer().await;
    let mut page = w.written(None).await;
    assert!(matches!(w.ask(keep(&page)).await, StoryAnswer::Kept { .. }));
    assert!(w.unsaved()[0].is_on_disk);
    let folder = paths(&w.t.dir).data_dir.join("drafts");
    let aside = folder.with_file_name("aside");
    std::fs::rename(&folder, &aside).expect("moved");
    std::fs::write(&folder, "").expect("in the way");

    page.input.title = "More words".into();
    let answer = w.ask(keep(&page)).await;
    assert!(matches!(answer, StoryAnswer::NotSent { .. }), "{answer:?}");
    let story = &w.unsaved()[0];
    assert!(!story.is_on_disk && story.title == "More words");

    std::fs::remove_file(&folder).expect("removed");
    std::fs::rename(&aside, &folder).expect("moved");
    assert!(matches!(w.ask(keep(&page)).await, StoryAnswer::Kept { .. }));
    assert!(w.unsaved()[0].is_on_disk);
}

/// The engine was started anew while the user typed.
#[tokio::test(start_paused = true)]
async fn an_engine_that_doesnt_know_a_draft_keeps_its_text() {
    let first = writer().await;
    let page = first.written(None).await;
    let w = writer().await;

    let answer = w.ask(keep(&page)).await;

    assert!(matches!(answer, StoryAnswer::Kept { .. }), "{answer:?}");
    assert_eq!(w.on_disk()[0].text, "Customers ask for it.");
}

#[tokio::test(start_paused = true)]
async fn a_draft_of_another_account_is_neither_shown_nor_sent() {
    let w = writer().await;
    let page = w.written(None).await;
    let other = JiraAccount {
        site: "other.example".into(),
        email: "lena@example.com".into(),
        board: 7,
    };

    let ask = |page: &StoryPage| w.t.engine.new_story(Some(other.clone()), send(page));

    // It isn't the draft of this account, so the text becomes one of the other.
    let StoryAnswer::NotSent { id, .. } = ask(&page).await else {
        panic!("not sent")
    };
    let theirs = StoryPage { id, ..page };
    let why = "This wasn't sent to Jira, because the account changed.".into();
    assert_eq!(ask(&theirs).await, StoryAnswer::NotSent { id, why });
    assert_eq!(w.count("create"), 0);
    // It's safe on the disk, but not for the eyes of this account.
    assert_eq!(w.on_disk().len(), 1);
    assert_eq!(w.unsaved(), []);
}

/// Another program with the same drafts was faster. Neither text may go.
#[tokio::test(start_paused = true)]
async fn a_draft_that_was_changed_elsewhere_isnt_sent_and_both_texts_stay() {
    let w = writer().await;
    let mut page = w.written(None).await;
    w.ask(keep(&page)).await;
    let mut theirs = w.on_disk().remove(0);
    theirs.text = "Theirs".into();
    let _ = drafts(&w.t.dir).save(&theirs).expect("saved");
    page.input.text = "Ours".into();

    let answer = w.send(&page).await;

    let StoryAnswer::NotSent { id, .. } = answer else {
        panic!("not sent, not {answer:?}")
    };
    assert_ne!(id, page.id);
    assert_eq!(w.count("create"), 0);
    let mut texts: Vec<_> = w.on_disk().into_iter().map(|draft| draft.text).collect();
    texts.sort();
    assert_eq!(texts, ["Ours", "Theirs"]);
    assert_eq!(w.unsaved().len(), 2);
}

#[tokio::test(start_paused = true)]
async fn a_draft_that_cant_be_read_is_reported() {
    let t = synced_engine().await;
    let store = drafts(&t.dir);
    let _ = store
        .save(&crate::story_draft::Draft::new(
            "PAY",
            "Story",
            &crate::story_draft::Template::default(),
        ))
        .expect("saved");
    let folder = t.dir.path().join("data/demo/drafts");
    for file in std::fs::read_dir(&folder).expect("the folder") {
        let path = file.expect("a file").path();
        if path.extension().is_some_and(|end| end == "json") {
            std::fs::write(path, "{").expect("written");
        }
    }

    t.engine.keep_drafts(Desk::new(store, None)).await;

    let problems = t.now().problems.clone();
    assert!(
        problems
            .iter()
            .any(|x| x.starts_with("Could not read the draft")),
        "{problems:?}"
    );
}

/// By the names that the user saw, not by the IDs of Jira.
#[tokio::test(start_paused = true)]
async fn values_that_the_work_type_doesnt_take_are_named() {
    let w = writer().await;
    let page = w.written(None).await;
    let kind = |page: &StoryPage, kind: &str| StoryRequest::Kind {
        id: page.id,
        typing: typing(page),
        input: page.input.clone(),
        kind: kind.into(),
    };
    let StoryAnswer::Page(mut bug) = w.ask(kind(&page, "Bug")).await else {
        panic!("a page")
    };
    let high = serde_json::json!({"id": "high"});
    bug.input.fields.insert("priority".into(), high);
    let StoryAnswer::Page(task) = w.ask(kind(&bug, "Task")).await else {
        panic!("a page")
    };

    let answer = w.send(&task).await;

    let text = "PAY-201 was created, but not all of it. Task has no Priority, so that stayed \
                behind.";
    assert_eq!(answer, StoryAnswer::Failed(text.into()));
}
