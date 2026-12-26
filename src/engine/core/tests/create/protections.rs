//! What keeps a story from being created twice, and a card from being stuck.

use std::sync::atomic::AtomicUsize;

use super::*;
use crate::story_draft::Draft;

/// A story whose answer got lost, and that no search found in two minutes.
async fn missing(takes: usize, sprint: Option<u64>) -> (Writer, StoryPage) {
    let w = writer().await;
    w.t.fake.on_create(lost(takes));
    w.t.fake.hide_new(true);
    let page = w.written(sprint).await;
    w.send(&page).await;
    w.ahead.store(125, Ordering::Relaxed);
    wait_ms(3_000).await;
    assert_eq!(w.stages(), [UnsavedStage::NotFound]);
    w.t.fake.on_create(after(0));
    (w, page)
}

fn look(page: &StoryPage) -> StoryRequest {
    StoryRequest::LookAgain { id: page.id }
}

#[tokio::test(start_paused = true)]
async fn looking_again_always_asks_jira() {
    let (w, page) = missing(1, None).await;
    let before = w.count("find");

    let answer = w.ask(look(&page)).await;
    assert!(matches!(&answer, StoryAnswer::Done(text) if text.starts_with("Jira doesn't show")));
    assert_eq!(
        (w.count("find"), w.stages()),
        (before + 1, vec![UnsavedStage::NotFound])
    );

    w.t.fake.on_find(failing(PortError::Offline));
    let answer = w.ask(look(&page)).await;
    assert!(matches!(&answer, StoryAnswer::Failed(_)), "{answer:?}");

    w.t.fake.on_find(after(0));
    w.t.fake.hide_new(false);
    assert_eq!(w.ask(look(&page)).await, done("Created PAY-201."));
    assert_eq!((w.stages(), w.count("create")), (vec![], 1));
}

/// Jira may only not know it yet.
#[tokio::test(start_paused = true)]
async fn a_look_that_was_too_early_says_so() {
    let w = writer().await;
    w.t.fake.on_create(lost(0));
    let page = w.written(None).await;
    w.send(&page).await;

    let answer = w.ask(look(&page)).await;

    let text = "It can't be known yet whether there is a story: Jira can take two minutes to show \
                it. cruisectl goes on looking.";
    assert_eq!(answer, done(text));
    assert_eq!(w.stages(), [UnsavedStage::Unclear]);
}

#[tokio::test(start_paused = true)]
async fn nothing_is_sent_if_jira_cant_be_searched_for_an_earlier_try() {
    let (w, page) = missing(1, None).await;
    w.t.fake.on_find(failing(PortError::Offline));

    let answer = w.ask(anyway(&page)).await;

    let StoryAnswer::NotSent { why, .. } = &answer else {
        panic!("nothing sent, not {answer:?}")
    };
    let text = "Nothing was sent, because Jira couldn't be searched for an earlier try.";
    assert!(why.starts_with(text), "{why}");
    assert_eq!(
        (w.count("create"), w.stages()),
        (1, vec![UnsavedStage::NotFound])
    );
}

/// An answer that nobody understands may come after the story was made.
#[tokio::test(start_paused = true)]
async fn an_answer_that_nobody_understands_is_as_good_as_none() {
    let w = writer().await;
    w.t.fake.on_create(fake::Reply {
        takes: 1,
        ..failing(PortError::Other("Jira's answer couldn't be read.".into()))
    });
    w.t.fake.hide_new(true);
    let page = w.written(None).await;

    assert_eq!(w.send(&page).await, StoryAnswer::Failed(LOST.into()));
    assert_eq!(w.stages(), [UnsavedStage::Unclear]);
    let again = w.send(&page).await;
    assert!(matches!(again, StoryAnswer::NotSent { .. }), "{again:?}");
    assert_eq!(w.count("create"), 1);
}

/// Someone else was faster than the search.
#[tokio::test(start_paused = true)]
async fn a_found_story_keeps_what_someone_gave_it_meanwhile() {
    let (w, page) = {
        let w = writer().await;
        w.t.fake.on_create(lost(1));
        w.t.fake.hide_new(true);
        let mut page = w.written(Some(43)).await;
        page.input.estimate = Some(5.0);
        w.t.fake.on_estimate(after(0));
        w.send(&page).await;
        (w, page)
    };
    let story = w.t.fake.stories().await;
    let story = story.iter().find(|x| x.title == TITLE).expect("made");
    let jira = &w.t.fake.world.jira;
    jira.estimate(&story.id, 8.0).await.expect("estimated");
    let moving = crate::ports::Moving {
        id: story.id.clone(),
        key: story.key.clone(),
        expected: None,
    };
    let change = crate::ports::SprintMove {
        stories: vec![moving],
        to: Some(42),
    };
    let refused = jira.set_sprint(&change).await.expect("moved");
    assert!(refused.is_empty(), "{refused:?}");
    w.t.fake.hide_new(false);

    assert_eq!(w.ask(look(&page)).await, done("Created PAY-201."));

    let story = w.t.story("PAY-201");
    assert_eq!((story.points, story.sprint), (Some(8.0), Some(42)));
}

/// The sprint started after the user agreed to the first try.
#[tokio::test(start_paused = true)]
async fn creating_it_anyway_asks_before_the_whole_team_sees_it() {
    let (w, page) = missing(0, Some(42)).await;

    let answer = w
        .ask(StoryRequest::CreateAnyway {
            id: page.id,
            confirmed: false,
        })
        .await;

    let question = "This story goes into the active sprint: “Sprint 42”. The whole team sees it at \
                    once. Create it?";
    assert_eq!(answer, StoryAnswer::NeedsConfirmation(question.into()));
    assert_eq!(w.count("create"), 1);
    assert_eq!(w.ask(anyway(&page)).await, done("Created PAY-201."));
}

/// A computer that was offline for a night.
#[tokio::test(start_paused = true)]
async fn the_search_goes_on_once_jira_is_back() {
    let w = writer().await;
    w.t.fake.on_create(lost(1));
    w.t.fake.on_find(failing(PortError::Offline));
    let page = w.written(None).await;
    w.send(&page).await;
    wait_ms(300_000).await;
    assert_eq!(w.stages(), [UnsavedStage::Unclear]);

    w.t.fake.on_find(after(0));
    w.t.engine.sync().await;
    wait_ms(10_000).await;

    assert_eq!((w.stages(), w.count("create")), (vec![], 1));
    assert!(w.is_on_board());
}

/// Such as after the project is gone.
#[tokio::test(start_paused = true)]
async fn an_unclear_story_can_be_thrown_away() {
    let w = writer().await;
    w.t.fake.on_create(lost(0));
    let page = w.written(None).await;
    w.send(&page).await;

    assert_eq!(w.throw_away(page.id).await, done(""));

    assert_eq!((w.stages(), w.on_disk()), (vec![], vec![]));
}

/// The disk hangs from the given save on until this returns. The clock stands
/// still as long as it works.
async fn ask_with_slow_disk(w: &Writer, disk: &AtomicUsize, at: usize, request: StoryRequest) {
    disk.store(at, Ordering::SeqCst);
    let engine = w.t.engine.clone();
    let asking = tokio::spawn(async move { engine.new_story(None, request).await });
    while disk.load(Ordering::SeqCst) > 1 {
        tokio::task::yield_now().await;
    }
    // Until the save has begun, there is no time limit to wait for.
    for _ in 0..200 {
        std::thread::sleep(Duration::from_millis(1));
        tokio::task::yield_now().await;
    }
    tokio::time::advance(Duration::from_secs(16)).await;
    let answer = asking.await.expect("no panic");
    // Only now does the save reach the disk.
    let before = drafts(&w.t.dir).all().expect("readable").drafts;
    disk.store(0, Ordering::SeqCst);
    while drafts(&w.t.dir).all().expect("readable").drafts == before {
        std::thread::sleep(Duration::from_millis(1));
    }
    let StoryAnswer::NotSent { why, .. } = &answer else {
        panic!("a slow disk, not {answer:?}")
    };
    assert_eq!(why, "The disk took too long.");
}

async fn with_slow_disk() -> (Writer, Arc<AtomicUsize>) {
    let t = synced_engine().await;
    let store = drafts(&t.dir);
    let disk = store.held.clone();
    let (ahead, pace) = (store.ahead.clone(), store.pace.clone());
    t.engine.keep_drafts(Desk::new(store, None)).await;
    (Writer { t, ahead, pace }, disk)
}

/// The save goes on although nobody waits for it any more.
#[tokio::test(start_paused = true)]
async fn a_save_that_took_too_long_isnt_taken_for_another_window() {
    let (w, disk) = with_slow_disk().await;
    let mut one = Window::of(&w.written(None).await);
    ask_with_slow_disk(&w, &disk, 1, one.keep()).await;

    one.page.input.text = "More".into();
    let answer = w.ask(one.keep()).await;

    let is_same = matches!(answer, StoryAnswer::Kept { moved: None, id, .. } if id == one.page.id);
    assert!(is_same, "{answer:?}");
    assert_eq!(w.texts(), ["More"]);
}

/// The draft says that it was sent, but nothing left after it.
#[tokio::test(start_paused = true)]
async fn a_story_whose_save_was_too_slow_can_be_sent_again() {
    let (w, disk) = with_slow_disk().await;
    let mut one = Window::of(&w.written(None).await);
    ask_with_slow_disk(&w, &disk, 2, one.send(true, true)).await;
    assert_eq!(w.count("create"), 0);

    assert_eq!(w.ask(one.send(true, true)).await, done("Created PAY-201."));

    assert_eq!((w.count("create"), w.on_disk()), (1, vec![]));
}

#[tokio::test(start_paused = true)]
async fn drafts_of_another_account_are_counted() {
    let w = writer().await;
    let mut other = Draft::new("PAY", "Story", &crate::story_draft::Template::default());
    other.account = Some(JiraAccount {
        site: "other.example".into(),
        email: "lena@example.com".into(),
        board: 7,
    });
    let _ = drafts(&w.t.dir).save(&other).expect("saved");

    let w = w.restarted().await;

    assert_eq!((w.t.now().elsewhere, w.unsaved()), (1, vec![]));
}

/// The computer slept, or the disk was slow.
#[tokio::test(start_paused = true)]
async fn nothing_leaves_long_after_its_draft_was_saved() {
    let w = writer().await;
    let page = w.written(None).await;
    w.pace.store(40, Ordering::Relaxed);

    let answer = w.send(&page).await;

    let StoryAnswer::NotSent { why, .. } = &answer else {
        panic!("nothing sent, not {answer:?}")
    };
    assert!(why.starts_with("This took too long"), "{why}");
    assert_eq!(w.count("create"), 0);
    assert_eq!(w.stages(), [UnsavedStage::Refused(why.clone())]);
    assert_eq!(w.texts(), ["Customers ask for it."]);
}

#[tokio::test(start_paused = true)]
async fn an_unclear_story_says_how_long_the_search_lasts() {
    let w = writer().await;
    w.t.fake.on_create(lost(0));
    let page = w.written(None).await;
    w.send(&page).await;
    let left = |w: &Writer| {
        let until = w.unsaved()[0].sought_until.expect("a time");
        until.duration_since(drafts(&w.t.dir).now()).as_secs()
    };
    assert!((120..=126).contains(&left(&w)), "{}", left(&w));

    // Another engine starts to look anew.
    let w = w.restarted().await;
    assert!((55..=126).contains(&left(&w)), "{}", left(&w));

    // Without Jira, nobody knows.
    w.t.fake.on_find(failing(PortError::Offline));
    wait_ms(130_000).await;
    assert_eq!(w.stages(), [UnsavedStage::Unclear]);
    assert_eq!(w.unsaved()[0].sought_until, None);
}

#[tokio::test(start_paused = true)]
async fn throwing_an_unclear_story_away_asks_first() {
    let w = writer().await;
    w.t.fake.on_create(lost(0));
    let page = w.written(None).await;
    w.send(&page).await;
    let throw = || StoryRequest::Drop {
        id: page.id,
        seen: None,
        known: None,
        texts: Vec::new(),
    };

    let answer = w.ask(throw()).await;
    let text = "Jira may have this story already.\n\
                │ Pay by card\n│ Customers ask for it.\nThrow it away?";
    assert_eq!(would_lose(answer).0, text);

    // A text that the user has never seen here.
    drop(found::edit(&w, &page, "One\n\nTwo\nThree\nFour\nFive\n"));
    let answer = w.ask(throw()).await;
    let text = "Jira may have this story already.\n\
                │ Pay by card\n│ Customers ask for it.\n\
                This text was still in your editor and goes with it:\n\
                “Pay by card”, “Description”:\n\
                │ One\n│ Two\n│ Three\n│ …\nThrow it away?";
    let (question, yes) = would_lose(answer);
    assert_eq!(question, text);
    assert_eq!((w.stages().len(), found::left(&w)), (1, 1));

    // Another one since the question.
    drop(found::edit(&w, &page, "Six"));
    let (question, yes) = would_lose(w.ask(yes).await);
    let has_both = question.contains("│ One") && question.contains("│ Six");
    assert!(has_both, "{question}");
    assert_eq!((w.stages().len(), found::left(&w)), (1, 2));

    w.ask(yes).await;
    assert_eq!((w.stages().len(), found::left(&w)), (0, 0));
}

#[tokio::test(start_paused = true)]
async fn the_question_says_which_of_two_sprints_with_one_name_it_is() {
    let (w, page) = missing(0, Some(42)).await;
    let new = crate::ports::NewSprint {
        name: "Sprint 42".into(),
        goal: String::new(),
    };
    w.t.fake.world.jira.create_sprint(&new).await.expect("made");
    w.t.engine.sync().await;

    let answer = w
        .ask(StoryRequest::CreateAnyway {
            id: page.id,
            confirmed: false,
        })
        .await;

    let question = "This story goes into the active sprint (ID 42): “Sprint 42”. The whole team \
                    sees it at once. Create it?";
    assert_eq!(answer, StoryAnswer::NeedsConfirmation(question.into()));
}
