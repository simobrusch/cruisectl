//! No text goes to a program that the settings or the user didn't allow.

use super::*;
use crate::ai::{Login, Service};
use crate::domain::AiTarget;

const WAITS: &str = "You haven't agreed yet that an AI program gets this note.";

/// A no isn't told to the engine, and the engine can end before a yes.
#[tokio::test(start_paused = true)]
async fn the_notes_are_drafts_before_the_question() {
    let a = author_with("").await;
    let request = write_all(&[NOTE, "Refunds in parts"]);

    let (_, asked) = consent(a.ask(request.clone()).await);

    let a = a.restarted().await;
    let texts = a.w.texts();
    assert!(texts[0].starts_with(NOTE) && texts[1].starts_with("Refunds in parts"));
    // There is a template to go on with.
    assert!(
        texts
            .iter()
            .all(|text| text.contains("## Acceptance criteria"))
    );
    let page = a.page(a.ids()[0]).await;
    assert_eq!((&*page.input.project, &*page.input.kind), ("PAY", "Story"));
    assert_eq!(page.notes, [WAITS]);

    a.ai.say(Ok(story("Refund a part", AI_TEXT)));
    let result = ended(a.ask(agreeing(request, asked)).await);
    assert_eq!(keys(&result.made), ["PAY-201", "PAY-202"]);
    assert_eq!(a.w.on_disk(), []);
}

#[tokio::test(start_paused = true)]
async fn a_yes_only_counts_for_drafts_that_still_wait() {
    let a = author_with("").await;
    let request = write_all(&["Gone", "Changed", "Stopped"]);
    let (_, asked) = consent(a.ask(request.clone()).await);
    let ids = a.ids();
    a.w.throw_away(ids[0]).await;
    let mut window = Window::open(&a.w, ids[1]).await;
    window.page.input.text = "My own words".into();
    a.w.ask(window.keep()).await;
    let stopped = |draft: &crate::story_draft::Draft| draft.left_by_ai(Some("Stopped.".into()));
    {
        let mut state = a.w.t.engine.lock();
        let entry = &mut state.new_stories.open;
        let entry = entry.iter_mut().find(|entry| entry.draft.id == ids[2]);
        let entry = entry.expect("a draft");
        entry.draft = stopped(&entry.draft);
    }

    let result = ended(a.ask(agreeing(request, asked)).await);

    assert!(!result.is_ok && result.made.is_empty(), "{}", result.text);
    assert!(a.ai.runs().is_empty());
    assert!(a.w.texts().contains(&"My own words".to_string()));
    assert_eq!(a.w.on_disk().len(), 2);
}

/// Such as after a lost connection, when nobody knows what arrived.
#[tokio::test(start_paused = true)]
async fn the_same_request_twice_makes_one_draft_and_one_story() {
    let a = author_with("").await;
    let request = write(NOTE);
    consent(a.ask(request.clone()).await);
    let (_, asked) = consent(a.ask(request.clone()).await);
    assert_eq!(a.w.on_disk().len(), 1);

    ended(a.ask(agreeing(request.clone(), asked)).await);
    let again = ended(a.ask(request).await);

    assert_eq!(again.text, "This note is a story already.");
    assert_eq!((a.w.count("create"), a.ai.runs().len()), (1, 1));
}

pub fn consent(answer: StoryAnswer) -> (String, AiTarget) {
    match answer {
        StoryAnswer::NeedsAiConsent {
            question, target, ..
        } => (question, *target),
        other => panic!("a question, not {other:?}"),
    }
}

fn failure(answer: StoryAnswer) -> String {
    let result = ended(answer);
    assert!(!result.is_ok && result.made.is_empty(), "{}", result.text);
    result.text
}

#[tokio::test(start_paused = true)]
async fn nothing_goes_to_a_program_before_the_user_agrees() {
    let a = author_with("").await;

    let request = write(NOTE);
    let (question, asked) = consent(a.ask(request.clone()).await);

    assert!(question.starts_with("May Claude Code write stories for PAY?"));
    assert_eq!(asked, target(Program::Claude));
    assert!(a.ai.runs().is_empty());
    assert_eq!(a.w.stages(), [UnsavedStage::AiStopped(WAITS.into())]);

    let result = ended(a.ask(agreeing(request, asked)).await);
    assert_eq!(keys(&result.made), ["PAY-201"]);
    assert_eq!(a.w.on_disk(), []);

    // The next one goes without a question, also after a restart.
    let a = a.restarted().await;
    a.ai.say(Ok(story("Something else entirely", AI_TEXT)));
    assert!(ended(a.ask(write("Something else")).await).is_ok);
}

#[tokio::test(start_paused = true)]
async fn another_address_needs_another_yes() {
    let a = author().await;
    let service = |address: &str| Service {
        setting: "ANTHROPIC_BASE_URL".into(),
        address: Some(address.into()),
    };
    let to = |address: &str| crate::ai::Status {
        problem: Some(AiError::OtherService {
            program: Program::Claude,
            services: vec![service(address)],
        }),
        ..ready(Program::Claude)
    };
    a.ai.is(to("https://one.example"));

    let request = write(NOTE);
    let (question, asked) = consent(a.ask(request.clone()).await);
    assert!(question.contains("https://one.example"), "{question}");
    assert!(a.ai.runs().is_empty());

    // It changed while the question was open.
    a.ai.statuses.lock().expect("lock").clear();
    a.ai.is(to("https://two.example"));
    let answer = a.ask(agreeing(request.clone(), asked)).await;
    let (question, asked) = consent(answer);
    assert!(question.contains("https://two.example"), "{question}");
    assert!(a.ai.runs().is_empty());

    assert!(ended(a.ask(agreeing(request, asked)).await).is_ok);
}

#[tokio::test(start_paused = true)]
async fn an_agent_that_is_not_allowed_is_not_offered() {
    let only_copilot = "[[repos]]\npath = \"/nowhere\"\njira_projects = [\"PAY\"]\n\
                        agents = [\"copilot\"]\n";
    let a = author_with(only_copilot).await;
    let request = write(NOTE);
    let (_, asked) = consent(a.ask(request.clone()).await);
    assert_eq!(asked, target(Program::Copilot));
    // Not even if a window says that the user agreed to it.
    let forced = agreeing(request, target(Program::Claude));
    let why = "Your settings allow no AI program for PAY. Look at \"programs\" under [ai], and at \
               \"agents\" of its repos.";
    let text = failure(a.ask(forced).await);
    assert_eq!(
        text,
        format!("Not created. {why} It's a draft in :backlog.")
    );

    let a = author_with("[ai]\nprograms = []\n").await;
    assert!(failure(a.ask(write(NOTE)).await).contains(why));
    assert!(a.ai.runs().is_empty());
}

/// The text would go to another company, whatever the user agreed to before.
#[tokio::test(start_paused = true)]
async fn the_next_program_is_never_used_without_a_question() {
    let a = author().await;
    a.ai.is(crate::ai::Status {
        login: Login::No,
        ..ready(Program::Claude)
    });

    for _ in 0..2 {
        let request = write(NOTE);
        let (question, asked) = consent(a.ask(request.clone()).await);
        assert!(
            question.starts_with(
                "Claude Code isn't logged in. Run this in a terminal: claude auth login\n\
                 May GitHub Copilot CLI write"
            ),
            "{question}"
        );
        assert_eq!(asked, target(Program::Copilot));
        a.ai.say(Err(AiError::TooSlow(Program::Copilot)));
        ended(a.ask(agreeing(request, asked)).await);
    }
}

#[tokio::test(start_paused = true)]
async fn with_a_mistake_in_the_settings_nothing_is_sent() {
    let a = author().await;
    let file = a.w.t.dir.path().join("settings.toml");
    std::fs::write(file, "[ai]\nprograms = [\"claud\"]\n").expect("write");

    let why = failure(a.ask(write(NOTE)).await);

    assert!(why.contains("Your settings have a mistake"), "{why}");
    assert!(a.ai.runs().is_empty());
}

#[tokio::test(start_paused = true)]
async fn the_consent_of_another_account_doesnt_count() {
    let a = author_with("").await;
    let other = serde_json::json!([{
        "account": {"site": "other.atlassian.net", "email": "alex@example.com", "board": 1},
        "target": target(Program::Claude),
    }]);
    for text in [other.to_string(), "[{".into()] {
        let file = a.w.t.dir.path().join("consents.json");
        std::fs::write(file, text).expect("write");
        consent(a.ask(write(NOTE)).await);
    }
    assert!(a.ai.runs().is_empty());
}
