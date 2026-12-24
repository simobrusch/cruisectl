//! Two windows with the same draft: one story, and no text gets lost.

use super::*;

const UNKNOWN: &str = "This story isn't known here any more. It may be in Jira already, so look at \
                       the board first. Your text is a draft now.";
const ALREADY: &str = "PAY-201 was created from this story already.";
const STALE: &str = "Another window changed this story meanwhile. Its text stays as it is, and \
                     yours is a draft of its own now.";

fn why(answer: &StoryAnswer) -> &str {
    match answer {
        StoryAnswer::NotSent { why, .. } => why,
        other => panic!("nothing sent, not {other:?}"),
    }
}

#[tokio::test(start_paused = true)]
async fn two_windows_that_send_at_once_create_one_story() {
    let w = writer().await;
    w.t.fake.on_create(after(3));
    let [mut one, mut two] = w.in_two_windows(None).await;

    let (first, second) = tokio::join!(w.ask(one.send(true, true)), w.ask(two.send(true, true)));

    assert_eq!(w.count("create"), 1);
    assert_eq!((first, second), (done("Created PAY-201."), done(ALREADY)));
    assert_eq!(w.on_disk(), []);
}

#[tokio::test(start_paused = true)]
async fn a_window_that_sends_later_creates_nothing_before_or_after_a_restart() {
    for restarts in [false, true] {
        let w = writer().await;
        let [mut one, mut two] = w.in_two_windows(None).await;
        let [mut three, _] = [Window::of(&two.page), Window::of(&two.page)];
        assert_eq!(w.ask(one.send(true, true)).await, done("Created PAY-201."));
        let w = if restarts { w.restarted().await } else { w };

        assert_eq!(w.ask(two.send(true, true)).await, done(ALREADY));
        assert_eq!((w.count("create"), w.on_disk()), (1, vec![]));

        // This one has a text that Jira doesn't have.
        three.page.input.text = "Another text".into();
        let answer = w.ask(three.send(true, true)).await;
        assert!(why(&answer).starts_with(ALREADY), "{answer:?}");
        assert_eq!(
            (w.count("create"), w.texts()),
            (1, vec!["Another text".into()])
        );

        // The user knows it now.
        three.hear(&answer);
        assert_ne!(three.page.id, one.page.id);
        assert_eq!(
            w.ask(three.send(true, true)).await,
            done("Created PAY-202.")
        );
    }
}

#[tokio::test(start_paused = true)]
async fn a_draft_that_the_other_window_threw_away_isnt_sent_at_once() {
    for restarts in [false, true] {
        let w = writer().await;
        let [one, mut two] = w.in_two_windows(None).await;
        w.ask(drop_it(one.page.id)).await;
        let w = if restarts { w.restarted().await } else { w };

        let answer = w.ask(two.send(true, true)).await;

        assert_eq!(why(&answer), UNKNOWN);
        assert_eq!((w.count("create"), w.on_disk().len()), (0, 1));
        two.hear(&answer);
        assert_ne!(two.page.id, one.page.id);
        assert_eq!(w.ask(two.send(true, true)).await, done("Created PAY-201."));
        assert_eq!((w.count("create"), w.on_disk()), (1, vec![]));
    }
}

#[tokio::test(start_paused = true)]
async fn a_late_save_never_brings_a_finished_story_back() {
    let w = writer().await;
    let [mut one, mut two] = w.in_two_windows(None).await;
    w.ask(one.send(true, true)).await;

    let same = w.ask(two.keep()).await;
    assert!(
        matches!(same, StoryAnswer::Kept { moved: None, .. }),
        "{same:?}"
    );
    assert_eq!(w.on_disk(), []);

    two.page.input.text = "More".into();
    let answer = w.ask(two.keep()).await;
    let StoryAnswer::Kept {
        moved: Some(moved),
        id,
        ..
    } = &answer
    else {
        panic!("a draft of its own, not {answer:?}")
    };
    assert!(moved.starts_with(ALREADY), "{moved}");
    assert_ne!(*id, one.page.id);

    // The user may have missed that.
    two.hear(&answer);
    let asks = w.ask(two.send(false, true)).await;
    let StoryAnswer::NeedsAgreement(problems) = asks else {
        panic!("a question, not {asks:?}")
    };
    assert!(problems[0].starts_with(ALREADY), "{problems:?}");
}

/// The second request left before the window heard of its new draft.
#[tokio::test(start_paused = true)]
async fn a_text_that_moved_is_found_again_and_not_sent_unread() {
    let w = writer().await;
    let [mut one, mut two] = w.in_two_windows(None).await;
    w.ask(one.send(true, true)).await;
    two.page.input.text = "More".into();
    w.ask(two.keep()).await;

    let answer = w.ask(two.send(true, true)).await;

    assert!(why(&answer).starts_with(ALREADY), "{answer:?}");
    assert_eq!((w.count("create"), w.texts()), (1, vec!["More".into()]));
}

#[tokio::test(start_paused = true)]
async fn a_window_never_throws_away_what_the_other_one_wrote_or_sent() {
    let w = writer().await;
    w.t.fake.on_create(lost(0));
    let [mut one, two] = w.in_two_windows(None).await;
    let throw = || StoryRequest::Drop {
        confirmed: true,
        texts: Vec::new(),
        id: two.page.id,
        seen: Some(two.seen.clone()),
    };
    one.page.input.text = "A long text".into();
    w.ask(one.keep()).await;

    let answer = w.ask(throw()).await;
    assert!(matches!(answer, StoryAnswer::Failed(_)), "{answer:?}");
    assert_eq!(w.texts(), ["A long text"]);

    w.ask(one.send(true, true)).await;
    let answer = w.ask(throw()).await;
    assert!(matches!(answer, StoryAnswer::Failed(_)), "{answer:?}");
    assert_eq!(w.stages(), [UnsavedStage::Unclear]);
}

#[tokio::test(start_paused = true)]
async fn the_later_window_never_writes_over_the_text_of_the_other_one() {
    for restarts in [false, true] {
        let w = writer().await;
        let [mut one, mut two] = w.in_two_windows(None).await;
        one.page.input.text = "A long text".into();
        w.ask(one.keep()).await;
        let w = if restarts { w.restarted().await } else { w };

        two.page.input.title = "Pay by cards".into();
        let answer = w.ask(two.keep()).await;

        assert_eq!(w.texts(), ["A long text", "Customers ask for it."]);
        let StoryAnswer::Kept { moved, .. } = &answer else {
            panic!("saved, not {answer:?}")
        };
        assert_eq!(moved.as_deref(), Some(STALE));
        // From here on, each has its own.
        two.hear(&answer);
        two.page.input.title = "Pay by any card".into();
        let answer = w.ask(two.keep()).await;
        assert!(
            matches!(answer, StoryAnswer::Kept { moved: None, .. }),
            "{answer:?}"
        );
        one.page.input.text = "A longer text".into();
        let answer = w.ask(one.keep()).await;
        assert!(
            matches!(answer, StoryAnswer::Kept { moved: None, .. }),
            "{answer:?}"
        );
        assert_eq!(w.on_disk().len(), 2);
    }
}

#[tokio::test(start_paused = true)]
async fn an_old_text_isnt_sent() {
    let w = writer().await;
    let [mut one, mut two] = w.in_two_windows(None).await;
    one.page.input.text = "Mine".into();
    w.ask(one.keep()).await;
    two.page.input.text = "Yours".into();

    let answer = w.ask(two.send(true, true)).await;

    assert_eq!(why(&answer), STALE);
    assert_eq!(
        (w.count("create"), w.texts()),
        (0, vec!["Mine".into(), "Yours".into()])
    );
}

/// A save that got lost with the engine leaves the draft at an older version of
/// the same window.
#[tokio::test(start_paused = true)]
async fn a_window_goes_on_after_a_save_that_got_lost() {
    let w = writer().await;
    let [mut one, _] = w.in_two_windows(None).await;
    one.page.input.text = "First".into();
    w.ask(one.keep()).await;
    let _ = one.keep();
    one.page.input.text = "Second".into();
    let w = w.restarted().await;

    let answer = w.ask(one.keep()).await;

    assert!(
        matches!(answer, StoryAnswer::Kept { moved: None, .. }),
        "{answer:?}"
    );
    assert_eq!(w.texts(), ["Second"]);
}

#[tokio::test(start_paused = true)]
async fn a_window_cant_send_or_change_a_story_whose_answer_got_lost_in_the_other() {
    let w = writer().await;
    w.t.fake.on_create(lost(0));
    let [mut one, mut two] = w.in_two_windows(Some(43)).await;
    w.ask(one.send(true, true)).await;
    assert_eq!(w.stages(), [UnsavedStage::Unclear]);

    let kind = StoryRequest::Kind {
        typing: two.typing(),
        id: two.page.id,
        input: two.page.input.clone(),
        kind: "Bug".into(),
    };
    let answer = w.ask(kind).await;
    assert!(matches!(answer, StoryAnswer::Failed(_)), "{answer:?}");
    assert_eq!(w.on_disk()[0].kind, "Story");

    // What this window has more isn't lost, but Jira may have the rest.
    two.page.input.text = "More".into();
    let answer = w.ask(two.send(true, true)).await;
    two.hear(&answer);
    assert_ne!(two.page.id, one.page.id, "{answer:?}");
    let early = w.ask(two.send(true, true)).await;
    assert!(why(&early).contains("two minutes"), "{early:?}");
    assert_eq!(w.count("create"), 1);
}

#[tokio::test(start_paused = true)]
async fn a_form_asks_before_it_sends_a_story_that_wasnt_found() {
    let w = writer().await;
    w.t.fake.on_create(lost(0));
    let [mut one, mut two] = w.in_two_windows(None).await;
    w.ask(one.send(true, true)).await;
    w.ahead.store(125, Ordering::Relaxed);
    wait_ms(3_000).await;
    assert_eq!(w.stages(), [UnsavedStage::NotFound]);
    w.t.fake.on_create(after(0));

    let answer = w.ask(two.send(true, false)).await;

    let question = "An earlier try may have created this story, though Jira didn't show it so \
                    far. Create it again?";
    assert_eq!(answer, StoryAnswer::NeedsConfirmation(question.into()));
    assert_eq!(w.count("create"), 1);
    assert_eq!(w.ask(two.send(true, true)).await, done("Created PAY-201."));
}

#[tokio::test(start_paused = true)]
async fn another_work_type_never_changes_the_story_of_the_other_window() {
    let w = writer().await;
    let [mut one, mut two] = w.in_two_windows(None).await;
    one.page.input.text = "Mine".into();
    w.ask(one.keep()).await;
    let kind = StoryRequest::Kind {
        typing: two.typing(),
        id: two.page.id,
        input: two.page.input.clone(),
        kind: "Bug".into(),
    };

    let StoryAnswer::Page(page) = w.ask(kind).await else {
        panic!("a page")
    };

    assert_eq!((&*page.input.kind, &page.notes[0][..]), ("Bug", STALE));
    assert_ne!(page.id, one.page.id);
    assert_eq!(w.texts(), ["Customers ask for it.", "Mine"]);
}
