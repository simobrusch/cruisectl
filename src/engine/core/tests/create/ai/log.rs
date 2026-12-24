//! The log says what was done, and never what a note or a story says.

use super::*;
use crate::domain::LogEntry;

fn entries(a: &Author) -> Vec<LogEntry> {
    a.w.t.now().log.clone()
}

/// The target and the result of the newest entry.
fn last(a: &Author) -> (String, String, String) {
    let log = entries(a);
    let target = log[0].target.clone().unwrap_or_default();
    (log[0].what.clone(), target, log[0].result.clone())
}

fn assert_silent(a: &Author) {
    let text = format!("{:?}", entries(a)).to_lowercase();
    for word in ["invoice", "customers", "bargain"] {
        assert!(!text.contains(word), "the log has a word of the user");
    }
}

#[tokio::test(start_paused = true)]
async fn a_draft_is_logged_with_its_program_and_no_text() {
    let a = author_with(DRAFT_FIRST).await;
    a.agree();

    ended(a.ask(write(NOTE)).await);

    let what = "write a story with Claude Code".to_string();
    assert_eq!(last(&a), (what, "PAY Story".into(), "ok, a draft".into()));
    assert_silent(&a);
}

#[tokio::test(start_paused = true)]
async fn why_a_story_waits_is_logged_in_fixed_words() {
    let a = author().await;
    let known = a.w.t.now().stories[0].title.clone();
    a.ai.say(Ok(story(&known, AI_TEXT)));
    ended(a.ask(write(NOTE)).await);
    assert_eq!(last(&a).2, "a draft: a similar story exists");
    assert!(
        !format!("{:?}", entries(&a)).contains(&known),
        "it has a title"
    );

    a.ai.say(Err(AiError::TooSlow(Program::Claude)));
    ended(a.ask(write(NOTE)).await);
    assert_eq!(last(&a).2, "a draft: the AI wrote nothing");

    a.w.t.fake.require("Team");
    ended(a.ask(write(NOTE)).await);
    assert_eq!(last(&a).2, "a draft: a field is missing");
    assert_silent(&a);
}

#[tokio::test(start_paused = true)]
async fn a_refused_or_lost_story_is_logged_without_its_title() {
    let a = author().await;
    let no = "“Pay by invoice” is no bargain.";
    a.w.t.fake.on_create(failing(PortError::Refused(no.into())));
    let result = ended(a.ask(write(NOTE)).await);
    assert!(result.text.contains(no), "{}", result.text);
    let what = "create a story, written by Claude Code".to_string();
    let no = "not created".to_string();
    let logged = entries(&a);
    let of = |entry: &LogEntry| (entry.what.clone(), entry.result.clone());
    assert!(
        logged
            .iter()
            .any(|entry| of(entry) == (what.clone(), no.clone()))
    );
    assert_silent(&a);

    let a = author().await;
    a.w.t.fake.on_create(lost(0));
    a.w.t.fake.hide_new(true);
    ended(a.ask(write(NOTE)).await);
    assert_eq!(last(&a).1, "PAY Story");
    assert_silent(&a);
}
