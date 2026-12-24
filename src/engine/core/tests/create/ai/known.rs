//! What cruisectl compares before it creates a story of an AI: with the board,
//! with what is on its way, and with the notes of the last day.

use super::super::super::fake::missing;
use super::*;
use crate::domain::{AiNote, FormKind};

/// A title that shares no word with [`AI_TITLE`].
const OTHER_TITLE: &str = "Let companies buy on account";

fn draft_of(a: &Author, title: &str) -> crate::story_draft::Draft {
    let drafts = a.w.on_disk();
    let draft = drafts.into_iter().find(|draft| draft.title == title);
    draft.unwrap_or_else(|| panic!("a draft with the title {title}"))
}

#[tokio::test(start_paused = true)]
async fn without_the_backlog_nothing_is_created() {
    let a = author().await;
    a.w.t.fake.on_fetch(missing(&[None]));
    a.w.t.engine.sync().await;

    let result = ended(a.ask(write(NOTE)).await);

    let why = "The backlog couldn't be read, so a story like this one may exist already.";
    let text = format!("Not created. {why} It's a draft in :backlog.");
    assert_eq!((result.text, result.is_ok), (text, false));
    assert_eq!(a.w.count("create"), 0);
    assert_eq!(a.w.stages(), [UnsavedStage::AiStopped(why.into())]);

    // Jira answers again.
    a.w.t.fake.on_fetch(fake::Reply::default());
    a.w.t.engine.sync().await;
    assert!(
        ended(a.ask(write("Something else")).await)
            .text
            .contains("very similar")
    );
}

#[tokio::test(start_paused = true)]
async fn a_board_that_nobody_has_read_yet_counts_as_missing() {
    let a = author().await;
    a.w.t.engine.lock().empty_board();

    let result = ended(a.ask(write(NOTE)).await);

    let why = "The board couldn't be read, so a story like this one may exist already.";
    assert!(result.text.contains(why), "{}", result.text);
    assert_eq!(a.w.count("create"), 0);

    let a = author().await;
    a.w.t
        .fake
        .on_fetch(failing(PortError::NoAnswer("Jira didn't answer.".into())));
    a.w.t.engine.sync().await;
    let result = ended(a.ask(write(NOTE)).await);
    assert!(result.text.contains(why), "{}", result.text);
    assert_eq!(a.w.count("create"), 0);
}

#[tokio::test(start_paused = true)]
async fn the_same_note_makes_one_story_whatever_the_ai_calls_it() {
    let a = author().await;
    a.ai.say(Ok(story(AI_TITLE, AI_TEXT)));
    a.ai.say(Ok(story(OTHER_TITLE, AI_TEXT)));
    a.ai.take(5);

    let again = format!("  {} ", NOTE.to_uppercase());
    let first = a.start(write(NOTE)).await;
    let second = a.ask(write(&again)).await;

    assert_eq!(
        keys(&ended(first.await.expect("no panic")).made),
        ["PAY-201"]
    );
    let why = "PAY-201 was made from the same note: “Pay by invoice”.";
    let text = format!("Not created. {why} It's a draft in :backlog.");
    assert_eq!(ended(second).text, text);
    assert_eq!(a.w.count("create"), 1);
    // The user may still want both.
    let page = a.page(a.ids()[0]).await;
    let mut window = Window::of(&page);
    let answer = a.w.ask(window.send(false, true)).await;
    let why = "PAY-201 was made from the same note.\n│ Pay by invoice";
    assert_eq!(answer, StoryAnswer::NeedsAgreement(vec![why.into()]));
    let answer = a.w.ask(window.send(true, true)).await;
    assert_eq!(answer, done("Created PAY-202."));
}

#[tokio::test(start_paused = true)]
async fn a_note_counts_for_a_day_also_after_a_restart() {
    let a = author().await;
    ended(a.ask(write(NOTE)).await);
    let a = a.restarted().await;
    a.ai.say(Ok(story(OTHER_TITLE, AI_TEXT)));

    let result = ended(a.ask(write(NOTE)).await);

    assert!(result.text.contains("PAY-201"), "{}", result.text);
    assert_eq!(a.w.count("create"), 1);
    // Only a hash of it stays.
    let folder = a.w.t.dir.path();
    let file = files_below(folder).into_iter();
    let mut file = file.filter(|file| file.ends_with("finished"));
    let text = std::fs::read_to_string(file.next().expect("the file")).expect("readable");
    assert!(!text.contains("invoice"), "it has the note");

    a.w.ask(drop_it(a.ids()[0])).await;
    a.w.ahead.store(25 * 60 * 60, Ordering::Relaxed);
    a.ai.say(Ok(story("Something quite different", AI_TEXT)));
    let result = ended(a.ask(write(NOTE)).await);
    assert_eq!(keys(&result.made), ["PAY-202"]);
}

pub(super) fn files_below(folder: &std::path::Path) -> Vec<std::path::PathBuf> {
    let entries = std::fs::read_dir(folder).expect("a folder");
    let paths = entries.map(|entry| entry.expect("an entry").path());
    let below = paths.flat_map(|path| {
        if path.is_dir() {
            files_below(&path)
        } else {
            vec![path]
        }
    });
    below.collect()
}

#[tokio::test(start_paused = true)]
async fn a_draft_from_the_same_note_counts_too() {
    let a = author_with(DRAFT_FIRST).await;
    a.agree();
    a.ai.say(Ok(story(AI_TITLE, AI_TEXT)));
    a.ai.say(Ok(story(OTHER_TITLE, AI_TEXT)));

    ended(a.ask(write(NOTE)).await);
    let result = ended(a.ask(write(NOTE)).await);

    let why = "Another draft was made from the same note: “Pay by invoice”.";
    assert!(result.text.contains(why), "{}", result.text);
}

#[tokio::test(start_paused = true)]
async fn a_story_that_was_taken_back_doesnt_count() {
    let a = author().await;
    let made = ended(a.ask(write(NOTE)).await).made;
    let back = AiRequest::TakeBack {
        id: made[0].id,
        confirmed: true,
    };
    assert_eq!(a.ask(back).await, done("PAY-201 is deleted."));
    let a = a.restarted().await;

    let result = ended(a.ask(write(NOTE)).await);

    assert_eq!(result.made.len(), 1, "{}", result.text);
}

#[tokio::test(start_paused = true)]
async fn an_epic_that_jira_doesnt_take_stops_at_the_draft() {
    let a = author().await;
    a.w.t.fake.lack(FormKind::Parent);
    let epic = a.w.t.now().stories[0].key.clone();
    let request = with_epic(write(NOTE), &epic);

    let result = ended(a.ask(request).await);

    let why = "Jira takes no epic for a Story here.";
    let text = format!("Not created. {why} It's a draft in :backlog.");
    assert_eq!((result.text, result.is_ok), (text, false));
    assert_eq!(a.w.count("create"), 0);
}

pub(super) fn with_epic(request: AiRequest, epic: &crate::domain::StoryKey) -> AiRequest {
    let AiRequest::Write {
        notes,
        is_other_way,
        agreed,
    } = request
    else {
        panic!("notes")
    };
    let note = |note| AiNote {
        epic: Some(epic.clone()),
        ..note
    };
    AiRequest::Write {
        notes: notes.into_iter().map(note).collect(),
        is_other_way,
        agreed,
    }
}

/// With another word, it's another story. The user hears of the close one.
#[tokio::test(start_paused = true)]
async fn a_story_that_is_only_close_is_named_and_stops_nothing() {
    let a = author().await;
    a.ai.say(Ok(story("Import users as CSV", AI_TEXT)));
    a.ai.say(Ok(story("Export users as CSV", AI_TEXT)));

    ended(a.ask(write(NOTE)).await);
    let result = ended(a.ask(write("Users have to get out again.")).await);

    let text = "Created PAY-202, written by Claude Code. Close to it: PAY-201 “Import users as \
                CSV”.";
    assert_eq!((&*result.text, result.is_ok), (text, true));
}

/// Such as another board that the user looked at before.
#[tokio::test(start_paused = true)]
async fn a_draft_of_another_account_doesnt_count() {
    let a = author().await;
    let page = a.w.written(None).await;
    let input = StoryInput {
        title: AI_TITLE.into(),
        ..page.input.clone()
    };
    a.w.ask(keep(&StoryPage { input, ..page })).await;
    a.w.t.engine.lock().new_stories.open[0].draft.account = Some(JiraAccount {
        site: "other.atlassian.net".into(),
        email: "alex@example.com".into(),
        board: 1,
    });

    let result = ended(a.ask(write(NOTE)).await);

    assert_eq!(keys(&result.made), ["PAY-201"], "{}", result.text);
}

#[tokio::test(start_paused = true)]
async fn a_draft_with_the_same_title_stops_it() {
    let a = author().await;
    let page = a.w.written(None).await;
    let input = StoryInput {
        title: AI_TITLE.into(),
        ..page.input.clone()
    };
    a.w.ask(keep(&StoryPage { input, ..page })).await;

    let result = ended(a.ask(write(NOTE)).await);

    let why = "There is a very similar story: “Pay by invoice”.";
    assert!(result.text.contains(why), "{}", result.text);
    assert_eq!(a.w.count("create"), 0);
    assert_eq!(draft_of(&a, AI_TITLE).title, AI_TITLE);
}

#[tokio::test(start_paused = true)]
async fn offline_or_for_another_account_nothing_is_sent() {
    let a = author().await;
    a.ai.take(5);
    let task = a.start(write(NOTE)).await;
    a.w.t.engine.lock().offline = true;
    let result = ended(task.await.expect("no panic"));
    assert!(!result.is_ok && result.made.is_empty(), "{}", result.text);
    assert_eq!((a.w.count("create"), a.w.count("find")), (0, 0));

    let a = author().await;
    a.ai.say(Ok(story(&"x".repeat(256), AI_TEXT)));
    let result = ended(a.ask(write(NOTE)).await);
    let why = "The title is too long: Jira takes 255 characters.";
    assert!(result.text.contains(why), "{}", result.text);
    assert_eq!((a.w.count("create"), a.w.count("find")), (0, 0));

    let a = author().await;
    a.ai.take(5);
    let task = a.start(write(NOTE)).await;
    a.w.t.engine.lock().whose.account = Some(JiraAccount {
        site: "other.atlassian.net".into(),
        email: "alex@example.com".into(),
        board: 1,
    });
    let result = ended(task.await.expect("no panic"));
    assert!(!result.is_ok && result.made.is_empty(), "{}", result.text);
    assert_eq!((a.w.count("create"), a.w.count("find")), (0, 0));
}

#[tokio::test(start_paused = true)]
async fn a_list_that_is_too_long_counts_as_not_read() {
    let a = author().await;
    a.w.t.engine.change(|state| {
        state.begin_fetch();
        state.take_jira(Ok(crate::ports::Fetched {
            data: None,
            missing: Vec::new(),
            cut: vec![crate::ports::Part::Stories(None)],
            problems: Vec::new(),
        }));
    });

    let result = ended(a.ask(write(NOTE)).await);

    let why = "The backlog is too long to be read in full, so a story like this one may exist \
               already.";
    let text = format!("Not created. {why} It's a draft in :backlog.");
    assert_eq!((result.text, a.w.count("create")), (text, 0));
}

/// A short note could be guessed from its hash.
#[tokio::test(start_paused = true)]
async fn the_hash_of_a_note_goes_after_a_day() {
    let a = author().await;
    ended(a.ask(write(NOTE)).await);
    let hash = crate::story_draft::note_hash(NOTE);
    let has_hash = || {
        let files = files_below(&a.w.t.dir.path().join("data"));
        let texts = files.iter().filter_map(|file| std::fs::read(file).ok());
        let mut texts = texts.map(|bytes| String::from_utf8_lossy(&bytes).into_owned());
        texts.any(|text| text.contains(&hash))
    };
    a.w.t.engine.sync().await;
    assert!(has_hash());

    a.w.ahead.store(25 * 60 * 60, Ordering::Relaxed);
    a.w.t.engine.sync().await;

    assert!(!has_hash(), "the hash is still there");
    // The story can still be taken back.
    assert_eq!(a.w.t.engine.lock().new_stories.finished.len(), 1);
}
