//! The AI of the demo. It starts no program and sends nothing: its answer is
//! made up from the note.

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use serde_json::json;
use tokio::time::sleep;
use tokio_util::sync::CancellationToken;

use crate::ai::{AiError, Answer, Choice, Job, Login, Programs, Reply, Status};

/// Long enough to see that it writes.
const TIME: Duration = Duration::from_secs(4);
const LONGEST_TITLE: usize = 60;

pub fn programs() -> Arc<dyn Programs> {
    Arc::new(MadeUp)
}

struct MadeUp;

#[async_trait]
impl Programs for MadeUp {
    async fn status(&self, choice: &Choice) -> Status {
        Status {
            program: choice.program,
            version: None,
            login: Login::Yes,
            login_command: String::new(),
            problem: None,
            notes: vec!["This is the demo: nothing is sent, and the answer is made up.".into()],
        }
    }

    async fn run(
        &self,
        _: &Choice,
        job: &Job,
        cancel: &CancellationToken,
    ) -> Result<Reply, AiError> {
        tokio::select! {
            () = cancel.cancelled() => return Err(AiError::Cancelled),
            () = sleep(TIME) => {}
        }
        let answer = match job.data["note"].as_str() {
            Some(note) => story(note),
            // Only a story that is checked has comments.
            None if job.data["comments"].is_array() => check(&job.data["title"]),
            None => ideas(),
        };
        Ok(Reply {
            answer: Answer::Checked(answer),
            left_out: Vec::new(),
        })
    }
}

fn ideas() -> serde_json::Value {
    let idea = |title: &str, benefit: &str, gap: &str, questions: &[&str]| {
        json!({
            "title": title, "benefit": benefit, "gap": gap, "nearest": "",
            "questions": questions,
        })
    };
    json!({"ideas": [
        idea(
            "Pay by invoice",
            "Companies can buy without a card.",
            "All ways to pay are for people with a card or a wallet.",
            &["Which customers may use it?", "After how many days is an invoice due?"],
        ),
        idea(
            "Split a payment between two cards",
            "Customers can finish a large order.",
            "An order fails if one card doesn't cover it.",
            &[],
        ),
        idea(
            "Tell customers why a payment was refused",
            "Customers know what to do next.",
            "A refused payment only says that it didn't work.",
            &["Which reasons may we show?"],
        ),
    ]})
}

/// Not each story is ready, so that there is something to see.
fn check(title: &serde_json::Value) -> serde_json::Value {
    let has_questions = title.as_str().is_some_and(|title| title.len() % 2 == 1);
    if !has_questions {
        return json!({"readiness": "ready", "reason": "", "parts": [], "questions": []});
    }
    json!({
        "readiness": "unclear",
        "reason": "The story doesn't say who may use this. The AI of the demo made this up.",
        "parts": [],
        "questions": [
            "Is this for all customers, or only for those with an account?",
            "What do customers see while it doesn't work?",
        ],
    })
}

/// Fits the template that cruisectl brings along.
fn story(note: &str) -> serde_json::Value {
    let line = note.split_whitespace().collect::<Vec<_>>().join(" ");
    let title: String = line.chars().take(LONGEST_TITLE).collect();
    let text = format!(
        "## User story\n\nAs a customer, I want this: {line}. Then I get what I came for \
         faster.\n\n## Acceptance criteria\n\n- [ ] It works on a phone and on a computer\n- [ ] \
         If something goes wrong, the customer sees what to do next\n- [ ] The team sees in the \
         numbers how often it is used\n\n## Notes\n\nThe AI of the demo made this up.\n"
    );
    json!({
        "title": title,
        "text": text,
        "questions": ["Which customers get it first?"],
        "questions_title": "Open questions",
    })
}
