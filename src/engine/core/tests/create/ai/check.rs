//! `:ready`: an AI checks a story, but only if nothing else can tell, and never twice.

use serde_json::json;

use super::consent::consent;
use super::*;
use crate::domain::{Holds, Readiness, ReadyBy, StoryKey, StoryMark};
use crate::ports::{NewComment, NewPost};

const CHECK: Uuid = Uuid::from_u128(9);
/// It has a text and criteria, so that only an AI can tell.
const WHOLE: &str = "PAY-155";
/// So does this one.
const OTHER: &str = "PAY-142";
/// It has no criteria.
const BARE: &str = "PAY-157";

fn check(key: &str) -> AiRequest {
    AiRequest::Check {
        id: CHECK,
        story: StoryKey(key.into()),
        agreed: None,
    }
}

fn answer(readiness: &str, reason: &str, questions: &[&str]) -> Answer {
    Answer::Checked(json!({
        "readiness": readiness, "reason": reason, "parts": [], "questions": questions,
    }))
}

/// The user has agreed that Claude checks stories.
async fn checker() -> Author {
    let a = author_with("").await;
    let consents = json!([
        {"account": null, "target": target(Program::Claude), "purpose": "Check"}
    ]);
    let file = a.w.t.dir.path().join("consents.json");
    std::fs::write(file, consents.to_string()).expect("write");
    a
}

fn done(answer: StoryAnswer) -> String {
    match answer {
        StoryAnswer::Done(text) => text,
        other => panic!("a result, not {other:?}"),
    }
}

fn failed(answer: StoryAnswer) -> String {
    match answer {
        StoryAnswer::Failed(text) => text,
        other => panic!("a failure, not {other:?}"),
    }
}

impl Author {
    async fn say(&self, key: &str, is_ready: bool) -> String {
        let key = StoryKey(key.into());
        done(self.w.ask(StoryRequest::SayReady { key, is_ready }).await)
    }

    fn mark(&self, key: &str) -> StoryMark {
        *self.w.t.story(key).mark.expect("a mark")
    }

    /// Somebody changes what the story says.
    async fn change(&self, key: &str) {
        let comment = NewPost::Comment(NewComment {
            key: StoryKey(key.into()),
            mark: Uuid::new_v4(),
            text: "Only cards for now.".into(),
            people: Vec::new(),
            answers: None,
            audience: None,
        });
        let sent = self.w.t.fake.world.jira.post(&comment).await;
        sent.expect("a comment");
    }
}

#[tokio::test(start_paused = true)]
async fn an_answer_is_told_and_stands_on_the_board() {
    let a = checker().await;
    a.ai.say(Ok(answer(
        "unclear",
        "Nobody says who may pay.",
        &["Who may pay?"],
    )));

    let text = done(a.ask(check(WHOLE)).await);

    assert_eq!(
        text,
        "PAY-155 is unclear, says Claude Code: Nobody says who may pay. :ready ask puts its \
         questions into a comment."
    );
    let mark = a.mark(WHOLE);
    assert_eq!(mark.by, ReadyBy::Agent("Claude Code".into()));
    assert_eq!(mark.answer.questions, ["Who may pay?"]);
    assert_eq!(mark.holds, Holds::Yes);
    let data = &a.ai.runs()[0].1;
    assert!(data["description"].as_str().is_some_and(|x| !x.is_empty()));
}

#[tokio::test(start_paused = true)]
async fn nobody_pays_twice_for_the_same_text() {
    let a = checker().await;
    a.ai.say(Ok(answer("ready", "", &[])));
    done(a.ask(check(WHOLE)).await);

    let a = a.restarted().await;
    let text = done(a.ask(check(WHOLE)).await);

    assert_eq!(
        text,
        "Nothing has changed since the last check: PAY-155 is ready, says Claude Code."
    );
    assert_eq!(a.ai.runs().len(), 1);
    a.change(WHOLE).await;
    a.ai.say(Ok(answer("ready", "", &[])));
    done(a.ask(check(WHOLE)).await);
    assert_eq!(a.ai.runs().len(), 2, "another text is another check");
}

#[tokio::test(start_paused = true)]
async fn two_windows_at_once_pay_once() {
    let a = checker().await;
    a.ai.take(30);
    a.ai.say(Ok(answer("ready", "", &[])));
    let first = a.start(check(WHOLE)).await;
    let second = AiRequest::Check {
        id: Uuid::from_u128(10),
        story: StoryKey(WHOLE.into()),
        agreed: None,
    };

    let second = a.begin(second);

    done(first.await.expect("no panic"));
    let text = done(second.await.expect("no panic"));
    assert!(text.starts_with("Nothing has changed"), "{text}");
    assert_eq!(a.ai.runs().len(), 1);
}

/// A check can wait for a long time until the one before it is done.
#[tokio::test(start_paused = true)]
async fn an_ai_that_is_forbidden_while_the_check_waits_gets_nothing() {
    let a = checker().await;
    a.ai.take(60);
    a.ai.say(Ok(answer("ready", "", &[])));
    let first = a.start(check(WHOLE)).await;
    let engine = a.w.t.engine.clone();
    let other = AiRequest::Check {
        id: Uuid::from_u128(10),
        story: StoryKey(OTHER.into()),
        agreed: None,
    };
    let second = tokio::spawn(async move { engine.new_story(None, StoryRequest::Ai(other)).await });
    wait_ms(10_000).await;

    let file = a.w.t.dir.path().join("settings.toml");
    std::fs::write(file, "[ai]\nprograms = []").expect("write");

    done(first.await.expect("no panic"));
    failed(second.await.expect("no panic"));
    assert_eq!(a.ai.runs().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn what_our_rules_know_costs_nothing_and_needs_no_yes() {
    let a = author_with("").await;

    let text = done(a.ask(check(BARE)).await);

    assert!(text.starts_with("PAY-157 is unclear: "), "{text}");
    assert!(a.ai.runs().is_empty());
    assert_eq!(a.mark(BARE).by, ReadyBy::Rules);
}

#[tokio::test(start_paused = true)]
async fn a_yes_to_writing_is_no_yes_to_checking() {
    // Writing is allowed.
    let a = author().await;

    let (question, asked) = consent(a.ask(check(WHOLE)).await);

    for part in [
        "check whether stories of PAY are ready",
        "its comments",
        "usage",
    ] {
        assert!(question.contains(part), "{question}");
    }
    assert!(a.ai.runs().is_empty());
    a.ai.say(Ok(answer("ready", "", &[])));
    let agreed = AiRequest::Check {
        id: CHECK,
        story: StoryKey(WHOLE.into()),
        agreed: Some(asked),
    };
    done(a.ask(agreed).await);
    // The yes to writing is still there.
    let result = ended(a.ask(write(NOTE)).await);
    assert!(result.is_ok);
}

#[tokio::test(start_paused = true)]
async fn what_can_not_be_read_is_never_ready() {
    let a = checker().await;
    for odd in [
        Ok(answer("yes", "", &[])),
        Ok(answer("unclear", "", &[])),
        Ok(Answer::Checked(json!({"readiness": "ready"}))),
        Ok(Answer::Raw("ready".into())),
    ] {
        a.ai.say(odd);

        let why = failed(a.ask(check(WHOLE)).await);

        assert!(why.contains("isn't checked"), "{why}");
        assert_eq!(a.w.t.story(WHOLE).mark, None);
    }
}

#[tokio::test(start_paused = true)]
async fn a_stopped_check_says_nothing_about_the_story() {
    let a = checker().await;
    a.ai.take(60);
    let checking = a.start(check(WHOLE)).await;

    done(a.ask(AiRequest::Stop { id: CHECK }).await);

    let why = failed(checking.await.expect("no panic"));
    assert_eq!(why, "You stopped the AI.");
    assert_eq!(a.w.t.story(WHOLE).mark, None);
}

#[tokio::test(start_paused = true)]
async fn a_story_that_changes_during_its_check_is_not_ready() {
    let a = checker().await;
    a.ai.take(60);
    a.ai.say(Ok(answer("ready", "", &[])));
    let checking = a.start(check(WHOLE)).await;

    a.change(WHOLE).await;

    let text = done(checking.await.expect("no panic"));
    assert!(text.ends_with("Check it again."), "{text}");
    assert_eq!(a.w.t.story(WHOLE).readiness, Readiness::Unknown);
    assert_eq!(a.mark(WHOLE).holds, Holds::Changed);
}

#[tokio::test(start_paused = true)]
async fn the_users_word_counts_more_than_any_other() {
    let a = checker().await;

    let text = a.say(BARE, true).await;

    assert!(text.starts_with("PAY-157 counts as ready"), "{text}");
    assert_eq!(a.w.t.story(BARE).readiness, Readiness::Ready);
    let text = done(a.ask(check(BARE)).await);
    assert!(text.ends_with("PAY-157 is ready, as you said."), "{text}");
    assert!(a.ai.runs().is_empty());

    a.say(BARE, false).await;
    assert_eq!(a.w.t.story(BARE).mark, None);
    let text = done(a.ask(check(BARE)).await);
    assert!(text.starts_with("PAY-157 is unclear"), "{text}");
}

#[tokio::test(start_paused = true)]
async fn a_word_during_a_check_beats_its_answer() {
    let a = checker().await;
    a.ai.take(60);
    a.ai.say(Ok(answer("unclear", "Who pays?", &[])));
    let checking = a.start(check(WHOLE)).await;

    a.say(WHOLE, true).await;

    let text = done(checking.await.expect("no panic"));
    assert!(text.starts_with("PAY-155 is ready, as you said."), "{text}");
    assert_eq!(a.mark(WHOLE).by, ReadyBy::Me);
}

/// A comment changes nothing about the user's word.
#[tokio::test(start_paused = true)]
async fn a_word_after_a_new_comment_beats_the_answer_too() {
    let a = checker().await;
    a.ai.take(60);
    a.ai.say(Ok(answer("unclear", "Who pays?", &[])));
    let checking = a.start(check(WHOLE)).await;

    a.change(WHOLE).await;
    a.say(WHOLE, true).await;

    let text = done(checking.await.expect("no panic"));
    assert!(text.ends_with("PAY-155 is ready, as you said."), "{text}");
    assert_eq!(a.mark(WHOLE).by, ReadyBy::Me);
    assert_eq!(a.w.t.story(WHOLE).readiness, Readiness::Ready);
}

#[tokio::test(start_paused = true)]
async fn only_a_word_of_the_user_can_be_taken_back() {
    let a = checker().await;
    a.ai.say(Ok(answer("ready", "", &[])));
    done(a.ask(check(WHOLE)).await);

    let text = a.say(WHOLE, false).await;

    assert!(text.contains("nothing has changed"), "{text}");
    assert_eq!(a.w.t.story(WHOLE).readiness, Readiness::Ready);
}

#[tokio::test(start_paused = true)]
async fn without_jira_nobody_calls_a_story_ready() {
    let a = checker().await;
    let key = StoryKey("PAY-9999".into());
    let said = StoryRequest::SayReady {
        key: key.clone(),
        is_ready: true,
    };

    failed(a.w.ask(said).await);
    failed(a.ask(check(&key.0)).await);

    assert!(a.ai.runs().is_empty());
}
