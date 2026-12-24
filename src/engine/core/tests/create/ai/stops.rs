//! The user stops the AI, or the engine ends, at every point of the way.

use super::*;

const ENDED: &str = "cruisectl ended while the AI was writing, so nothing was created.";

#[tokio::test(start_paused = true)]
async fn a_restart_while_the_agent_writes_creates_nothing_twice() {
    let a = author().await;
    a.ai.take(60);
    let task = a.start(write(NOTE)).await;

    let a = a.restarted().await;
    wait_ms(120_000).await;

    assert!(ended(task.await.expect("no panic")).made.is_empty());
    assert_eq!(a.w.count("create"), 0);
    assert_eq!(a.ai.runs().len(), 1);
    assert_eq!(a.w.stages(), [UnsavedStage::AiStopped(ENDED.into())]);
    assert!(a.w.texts()[0].starts_with(NOTE));
}

/// Nothing of the old engine runs any more, as after a power cut.
#[tokio::test(start_paused = true)]
async fn after_a_crash_the_note_is_a_draft_and_no_ai_starts() {
    let a = author().await;
    a.ai.take(600);
    let task = a.start(write(NOTE)).await;
    let [draft] = &a.w.on_disk()[..] else {
        panic!("one draft")
    };
    assert!(draft.ai.as_ref().is_some_and(|ai| ai.is_writing));
    task.abort();

    let engine = Engine::new(a.w.t.fake.ports(), open_store(&a.w.t.dir), true);
    engine
        .keep_drafts(Desk::new(drafts(&a.w.t.dir), None))
        .await;
    wait_ms(120_000).await;

    let unsaved = engine.subscribe().borrow().unsaved.clone();
    assert_eq!(unsaved[0].stage, UnsavedStage::AiStopped(ENDED.into()));
    assert_eq!((a.w.count("create"), a.ai.runs().len()), (0, 1));
}

#[tokio::test(start_paused = true)]
async fn a_restart_while_the_story_is_sent_finds_it() {
    let a = author().await;
    a.w.t.fake.on_create(lost(1));

    let result = ended(a.ask(write(NOTE)).await);

    assert_eq!((&*result.text, result.is_ok), (LOST, false));
    assert_eq!(a.w.stages(), [UnsavedStage::Unclear]);
    let a = a.restarted().await;
    wait_ms(60_000).await;
    assert_eq!(a.w.stages(), []);
    assert_eq!(a.w.t.story("PAY-201").title, AI_TITLE);
    assert_eq!((a.w.count("create"), a.ai.runs().len()), (1, 1));
}

#[tokio::test(start_paused = true)]
async fn a_stopped_ai_creates_nothing() {
    let a = author().await;
    a.ai.take(60);
    let task = a.start(write_all(&[NOTE, "Refunds"])).await;
    let [first, second] = a.ids()[..] else {
        panic!("two cards")
    };

    // The second one hasn't started yet.
    for id in [second, first] {
        assert_eq!(a.ask(AiRequest::Stop { id }).await, done(""));
    }

    assert!(ended(task.await.expect("no panic")).made.is_empty());
    let why = UnsavedStage::AiStopped("You stopped the AI.".into());
    assert_eq!(a.w.stages(), [why.clone(), why]);
    assert_eq!((a.w.count("create"), a.ai.runs().len()), (0, 1));
    let late = "The AI is done with this story already, so it can't be stopped.";
    assert_eq!(
        a.ask(AiRequest::Stop { id: first }).await,
        StoryAnswer::Failed(late.into())
    );
}

/// The orderly end of the engine leaves time to save.
#[tokio::test(start_paused = true)]
async fn an_ending_engine_stops_the_ai_and_starts_none() {
    let a = author().await;
    a.ai.take(600);
    let task = a.start(write(NOTE)).await;

    a.w.t.engine.give_up_waiting();

    assert!(ended(task.await.expect("no panic")).made.is_empty());
    let [draft] = &a.w.on_disk()[..] else {
        panic!("one draft")
    };
    assert_eq!(draft.ai_reason(), Some(ENDED));
    assert!(ended(a.ask(write("Refunds")).await).made.is_empty());
    assert_eq!((a.w.on_disk().len(), a.ai.runs().len()), (1, 1));
}

#[tokio::test(start_paused = true)]
async fn without_a_disk_no_ai_starts_and_nothing_is_sent() {
    let a = author().await;
    std::fs::write(a.w.t.dir.path().join("data"), "").expect("no folder");

    let result = ended(a.ask(write(NOTE)).await);

    assert!(result.made.is_empty() && !result.is_ok);
    assert!(a.ai.runs().is_empty());
    assert_eq!(a.w.count("create"), 0);
    // It's still in the window.
    assert!(matches!(&a.w.stages()[..], [UnsavedStage::AiStopped(_)]));
}

/// Between the AI and Jira, the draft says why Jira doesn't have it.
#[tokio::test(start_paused = true)]
async fn a_crash_right_before_the_story_is_sent_is_told() {
    let a = author().await;
    a.ai.take(5);
    let task = a.start(write(NOTE)).await;
    a.until_it_is_sent().await;
    let held = a.held.clone();
    task.abort();

    let a = a.restarted().await;
    let stages = a.w.stages();
    // The test can't end before the save.
    held.store(0, Ordering::SeqCst);

    let why = "cruisectl ended before Jira got this story.";
    assert_eq!(stages, [UnsavedStage::AiStopped(why.into())]);
    assert_eq!(a.w.count("create"), 0);
}

/// Two windows ask at the same time. One program at once is enough for the
/// computer and for the limits of a subscription.
#[tokio::test(start_paused = true)]
async fn one_ai_writes_at_a_time() {
    let a = author().await;
    a.ai.take(60);
    let first = a.start(write(NOTE)).await;
    let second = a.begin(write("Refunds"));

    wait_ms(30_000).await;
    assert_eq!((a.w.stages().len(), a.ai.runs().len()), (2, 1));
    ended(first.await.expect("no panic"));
    ended(second.await.expect("no panic"));
    assert_eq!(a.ai.runs().len(), 2);
}

/// Another cruisectl with the same drafts, such as one of another version.
#[tokio::test(start_paused = true)]
async fn a_draft_that_somebody_else_changed_is_not_sent() {
    let a = author().await;
    a.ai.take(5);
    let task = a.start(write(NOTE)).await;
    let store = drafts(&a.w.t.dir);
    let mut theirs = a.w.on_disk().remove(0);
    theirs.title = "Their own title".into();
    let _ = store.save(&theirs).expect("saved");

    let result = ended(task.await.expect("no panic"));

    let why = "Another cruisectl changed or sent this story meanwhile";
    assert!(result.text.contains(why), "{}", result.text);
    assert_eq!((a.w.count("create"), a.w.count("find")), (0, 0));
    let titles: Vec<_> = a.w.on_disk().into_iter().map(|x| x.title).collect();
    assert!(titles.iter().any(|title| title == "Their own title"));
}

#[tokio::test(start_paused = true)]
async fn the_card_says_why_a_story_couldnt_be_sent() {
    let a = author().await;
    a.ai.take(5);
    let task = a.start(write(NOTE)).await;
    a.until_it_is_sent().await;
    std::fs::rename(a.w.t.dir.path().join("data"), a.w.t.dir.path().join("away")).expect("moved");
    std::fs::write(a.w.t.dir.path().join("data"), "").expect("no folder");
    a.held.store(0, Ordering::SeqCst);

    let result = ended(task.await.expect("no panic"));

    assert!(!result.is_ok && result.made.is_empty());
    let [UnsavedStage::AiStopped(why)] = &a.w.stages()[..] else {
        panic!("the card has no reason")
    };
    // Without the texts, which have a path.
    assert!(result.text.contains(why.as_str()), "another reason");
    assert_eq!(a.w.count("create"), 0);
}

#[tokio::test(start_paused = true)]
async fn a_note_can_be_stopped_while_the_program_is_checked() {
    let a = author().await;
    a.ai.check_for(10);
    let task = a.begin(write(NOTE));
    wait_ms(1_000).await;

    let [card] = &a.w.unsaved()[..] else {
        panic!("a card from the first second")
    };
    assert_eq!(card.stage, UnsavedStage::AiWrites("An AI".into()));
    assert_eq!(a.ask(AiRequest::Stop { id: card.id }).await, done(""));
    wait_ms(100).await;

    assert!(task.is_finished(), "it waits for the check");
    let result = ended(task.await.expect("no panic"));
    let text = "Not created. You stopped the AI. It's a draft in :backlog.";
    assert_eq!(result.text, text);
    wait_ms(60_000).await;
    assert_eq!((a.w.count("create"), a.ai.runs().len()), (0, 0));
}

/// Jira may be offline, and the note is safe all the same.
#[tokio::test(start_paused = true)]
async fn a_note_is_a_draft_before_jira_is_asked() {
    let a = author().await;
    a.w.t.fake.fail_forms(true);
    let result = ended(a.ask(write(NOTE)).await);
    assert!(
        result.text.contains("It's a draft in :backlog."),
        "{}",
        result.text
    );
    assert_eq!(a.w.texts(), [NOTE]);
    assert!(a.ai.runs().is_empty());

    let a = a.restarted().await;
    a.w.t.fake.fail_forms(false);
    let page = a.page(a.ids()[0]).await;
    assert_eq!((&*page.input.project, &*page.input.kind), ("PAY", "Story"));
    assert!(page.input.text.starts_with(NOTE) && page.input.text.contains("## Notes"));
}

/// As after a power cut: a note is on disk before the check of the program.
#[tokio::test(start_paused = true)]
async fn after_a_crash_during_the_check_the_note_is_a_draft() {
    let a = author().await;
    a.ai.check_for(600);
    let task = a.begin(write(NOTE));
    wait_ms(1_000).await;
    task.abort();

    let a = a.restarted().await;

    assert_eq!(a.w.stages(), [UnsavedStage::AiStopped(ENDED.into())]);
    assert!(a.w.texts()[0].starts_with(NOTE));
    assert!(a.ai.runs().is_empty());
}
