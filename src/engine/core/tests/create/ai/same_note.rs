//! What a note counts for while there is a draft or a story from it already.

use super::super::found::edit;
use super::known::files_below;
use super::older::{log_in, log_out};
use super::support::*;
use super::*;

/// What the user hears if the note may be a story already.
const PERHAPS: &str = "Another story from the same note may already be in Jira, see :backlog.\n\
                       │ Customers want to pay by invoice.";
const WORDS: &str = "It isn't clear who pays the fee.";

/// The draft of a try without an AI, as its form shows it.
async fn bare_note(a: &Author) -> StoryPage {
    log_out(a);
    ended(a.ask(write(NOTE)).await);
    let page = a.page(a.ids()[0]).await;
    log_in(a);
    page
}

fn waits(why: &str) -> String {
    format!("Not created. {why} It's a draft in :backlog.")
}

async fn newest(a: &Author, old: Uuid) -> Window {
    let ids = a.ids();
    let new = ids.iter().find(|id| **id != old).expect("a second draft");
    Window::open(&a.w, *new).await
}

#[tokio::test(start_paused = true)]
async fn a_note_whose_story_may_be_in_jira_makes_no_second_one() {
    let a = author().await;
    let page = bare_note(&a).await;
    a.w.t.fake.on_create(lost(1));
    a.w.t.fake.hide_new(true);
    assert_eq!(a.w.send(&page).await, StoryAnswer::Failed(LOST.into()));
    a.w.t.fake.on_create(after(0));

    let result = ended(a.ask(write(NOTE)).await);

    assert_eq!(
        (result.text, result.is_ok),
        (waits(&crate::domain::in_line(PERHAPS)), false)
    );
    assert_eq!(a.w.count("create"), 1);
    // Only a yes to exactly this creates it all the same.
    let mut window = newest(&a, page.id).await;
    let answer = a.w.ask(window.send(false, true)).await;
    assert_eq!(answer, StoryAnswer::NeedsAgreement(vec![PERHAPS.into()]));
    let answer = a.w.ask(window.send(true, true)).await;
    assert_eq!(answer, done("Created PAY-202."));
}

#[tokio::test(start_paused = true)]
async fn a_note_whose_story_is_being_sent_makes_no_second_one() {
    let a = author().await;
    let page = bare_note(&a).await;
    a.w.t.fake.on_create(after(5));
    let engine = a.w.t.engine.clone();
    let request = send(&page);
    let sending = tokio::spawn(async move { engine.new_story(None, request).await });
    while a.w.count("create") == 0 {
        wait_ms(10).await;
    }

    let result = ended(a.ask(write(NOTE)).await);

    let why = "Another story from the same note is being sent to Jira, see :backlog: \
               “Customers want to pay by invoice.”.";
    assert_eq!((result.text, result.is_ok), (waits(why), false));
    let sent = sending.await.expect("no panic");
    assert_eq!(sent, done("Created PAY-201."));
    assert_eq!(a.w.count("create"), 1);
}

#[tokio::test(start_paused = true)]
async fn a_draft_that_jira_refused_stays_and_counts() {
    let a = author().await;
    let page = bare_note(&a).await;
    let refusal = PortError::Refused("The project is closed.".into());
    a.w.t.fake.on_create(failing(refusal));
    a.w.send(&page).await;
    let refused = UnsavedStage::Refused("The project is closed.".into());
    assert!(a.w.stages().contains(&refused), "{:?}", a.w.stages());
    a.w.t.fake.on_create(after(0));

    let result = ended(a.ask(write(NOTE)).await);

    let why = "Another draft was made from the same note: “Customers want to pay by invoice.”.";
    assert_eq!(result.text, waits(why));
    assert_eq!(a.w.count("create"), 1);
    assert!(a.w.stages().contains(&refused), "{:?}", a.w.stages());
}

/// A window was closed while the text was in the user's editor.
#[tokio::test(start_paused = true)]
async fn a_draft_with_words_in_an_editor_stays() {
    let a = author().await;
    let page = bare_note(&a).await;
    drop(edit(&a.w, &page, WORDS));

    let result = ended(a.ask(write(NOTE)).await);

    assert!(result.text.contains("the same note"), "{}", result.text);
    assert_eq!(a.w.count("create"), 0);
    assert!(a.ids().contains(&page.id), "the draft is gone");
    let found = a.page(page.id).await.found.map(|found| found.text);
    assert_eq!(found.as_deref(), Some(WORDS));
}

/// A form that is open in one window, while the other one tries the note again.
#[tokio::test(start_paused = true)]
async fn a_form_names_the_story_that_an_ai_still_writes() {
    let a = author().await;
    let mut window = Window::of(&bare_note(&a).await);
    a.ai.take(60);
    let task = a.start(write(NOTE)).await;
    let answer = a.w.ask(window.send(false, true)).await;
    let StoryAnswer::NotSent { why, .. } = &answer else {
        panic!("a warning, not {answer:?}")
    };
    let place = "Another try with the same note took the place of this draft. Your text is a \
                 draft of its own now.";
    assert_eq!(why, place);
    window.hear(&answer);

    let answer = a.w.ask(window.send(false, true)).await;

    let why = "An AI is writing a story from the same note, see :backlog.";
    let StoryAnswer::NeedsAgreement(doubts) = &answer else {
        panic!("a question, not {answer:?}")
    };
    assert!(doubts.iter().any(|doubt| doubt == why), "{doubts:?}");
    // The user hasn't said yes, so there are two drafts and no story.
    let result = ended(task.await.expect("no panic"));
    assert!(result.text.contains("the same note"), "{}", result.text);
    assert_eq!((a.w.count("create"), a.ids().len()), (0, 2));
}

#[tokio::test(start_paused = true)]
async fn an_answer_that_nobody_has_seen_stays_until_there_is_another() {
    let a = author().await;
    a.ai.say(Ok(Answer::Raw(WORDS.into())));
    ended(a.ask(write(NOTE)).await);
    let has_answer = || a.w.texts().iter().any(|text| text.contains(WORDS));
    assert!(has_answer());

    log_out(&a);
    ended(a.ask(write(NOTE)).await);
    assert!(has_answer(), "a try without an answer removed it");
    log_in(&a);
    a.ai.say(Err(AiError::Cancelled));
    ended(a.ask(write(NOTE)).await);
    assert!(has_answer(), "a try that failed removed it");

    let result = ended(a.ask(write(NOTE)).await);

    assert_eq!(keys(&result.made), ["PAY-201"], "{}", result.text);
    assert_eq!(a.w.on_disk(), []);
}

/// It is a whole story, though it looks like a draft that has only the note.
#[tokio::test(start_paused = true)]
async fn a_story_that_begins_with_the_note_stays() {
    let a = author().await;
    a.w.t.fake.require("Team");
    let text = format!("{NOTE}\n\n{AI_TEXT}");
    a.ai.say(Ok(story(AI_TITLE, &text)));
    ended(a.ask(write(NOTE)).await);
    let old = a.ids()[0];

    ended(a.ask(write(NOTE)).await);

    assert!(a.ids().contains(&old), "the story is gone");
}

#[tokio::test(start_paused = true)]
async fn create_anyway_names_the_other_story_of_the_note() {
    let a = author().await;
    let page = bare_note(&a).await;
    a.w.t.fake.on_create(lost(0));
    a.w.send(&page).await;
    a.w.ahead.store(125, Ordering::Relaxed);
    wait_ms(3_000).await;
    assert_eq!(a.w.stages(), [UnsavedStage::NotFound]);
    a.w.t.fake.on_create(after(0));
    ended(a.ask(write(NOTE)).await);
    let mut window = newest(&a, page.id).await;
    let made = a.w.ask(window.send(true, true)).await;
    assert_eq!(made, done("Created PAY-201."));

    let asked = StoryRequest::CreateAnyway {
        id: page.id,
        confirmed: false,
    };
    let answer = a.w.ask(asked).await;

    let question = "PAY-201 was made from the same note.\n│ Pay by invoice\n\
                    Create this one too?";
    assert_eq!(answer, StoryAnswer::NeedsConfirmation(question.into()));
    assert_eq!(a.w.count("create"), 2);
    let answer = a.w.ask(anyway(&page)).await;
    assert_eq!(answer, done("Created PAY-202."));
}

/// Both were asked whether the program may have the note.
#[tokio::test(start_paused = true)]
async fn a_late_yes_hears_where_its_note_is() {
    let a = author_with("").await;
    let (first, second) = (write(NOTE), write(NOTE));
    for request in [&first, &second] {
        let answer = a.ask(request.clone()).await;
        assert!(matches!(answer, StoryAnswer::NeedsAiConsent { .. }));
    }
    let yes = |request| agreeing(request, target(Program::Claude));

    let early = ended(a.ask(yes(first.clone())).await);

    let draft = "This note was used again meanwhile. Another draft was made from the \
                 same note: “Customers want to pay by invoice.”.";
    assert_eq!((&*early.text, &*early.unsaved), (draft, &[][..]));
    let made = ended(a.ask(yes(second)).await);
    assert_eq!(keys(&made.made), ["PAY-201"], "{}", made.text);
    let late = ended(a.ask(yes(first)).await);
    let story = "This note was used again meanwhile. PAY-201 was made from the same note: \
                 “Pay by invoice”.";
    assert_eq!((&*late.text, &*late.unsaved), (story, &[][..]));
    assert_eq!(a.w.count("create"), 1);
}

/// The file with the drafts that became stories, and a place to put it aside.
fn finished_file(a: &Author) -> [std::path::PathBuf; 2] {
    let mut files = files_below(a.w.t.dir.path()).into_iter();
    let file = files.find(|file| file.ends_with("finished"));
    let file = file.expect("the file");
    [file.clone(), a.w.t.dir.path().join("aside")]
}

/// Nobody can read it from now on.
fn block(file: &std::path::Path, aside: &std::path::Path) {
    std::fs::rename(file, aside).expect("moved");
    std::fs::create_dir(file).expect("in its place");
}

fn unblock(file: &std::path::Path, aside: &std::path::Path) {
    std::fs::remove_dir(file).expect("empty");
    std::fs::rename(aside, file).expect("moved back");
}

fn has_trouble(a: &Author) -> bool {
    let now = a.w.t.now();
    let mut problems = now.problems.iter();
    problems.any(|line| line.contains("which drafts became stories"))
}

#[tokio::test(start_paused = true)]
async fn a_list_of_stories_that_cant_be_read_keeps_what_it_has() {
    let a = author().await;
    ended(a.ask(write(NOTE)).await);
    let [file, aside] = finished_file(&a);
    block(&file, &aside);
    a.ai.say(Ok(story("Refunds in parts", AI_TEXT)));
    let result = ended(a.ask(write("Refunds in parts")).await);
    assert_eq!(keys(&result.made), ["PAY-202"], "{}", result.text);
    assert!(has_trouble(&a), "{:?}", a.w.t.now().problems);
    a.w.ahead.store(25 * 60 * 60, Ordering::Relaxed);
    a.w.t.engine.sync().await;
    assert!(has_trouble(&a), "{:?}", a.w.t.now().problems);
    assert_eq!(a.w.t.engine.lock().new_stories.finished.len(), 2);

    unblock(&file, &aside);
    a.w.t.engine.sync().await;

    assert!(!has_trouble(&a), "{:?}", a.w.t.now().problems);
    let known = drafts(&a.w.t.dir).finished().expect("readable");
    let mut known: Vec<_> = known.into_iter().map(|one| one.key.0).collect();
    known.sort();
    assert_eq!(known, ["PAY-201", "PAY-202"]);
}

#[tokio::test(start_paused = true)]
async fn without_the_list_of_stories_no_note_makes_one() {
    let a = author().await;
    ended(a.ask(write(NOTE)).await);
    let [file, aside] = finished_file(&a);
    block(&file, &aside);
    let a = a.restarted().await;
    assert!(has_trouble(&a), "{:?}", a.w.t.now().problems);

    let other = write("Refunds in parts");
    a.ai.say(Ok(story("Refunds in parts", AI_TEXT)));
    let result = ended(a.ask(other).await);

    let why = "cruisectl can't read which drafts became stories, so this note may be one already.";
    assert_eq!(result.text, waits(why));
    assert_eq!(a.w.count("create"), 1);
    unblock(&file, &aside);
    a.w.t.engine.sync().await;
    assert!(!has_trouble(&a), "{:?}", a.w.t.now().problems);
    a.ai.say(Ok(story("Something quite different", AI_TEXT)));
    let result = ended(a.ask(write(NOTE)).await);
    assert!(result.text.contains("PAY-201"), "{}", result.text);
    assert_eq!(a.w.count("create"), 1);
}
