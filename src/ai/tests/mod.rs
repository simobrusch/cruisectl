//! Every test runs with each program, all of them played by `fake.sh`.

mod addresses;
mod answers;
pub(crate) mod fake;
mod hidden;
mod isolation;
mod privacy;
mod processes;
mod services;
mod status;

use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use super::*;
use fake::{Fake, Kind};

/// Must never show up outside of the prompt.
const PRIVATE: &str = "PAY-7 the secret merger";

fn job() -> Job {
    let field = |name, most| Field {
        name,
        meaning: "One line",
        shape: Shape::Text { most },
        is_required: true,
    };
    Job {
        instructions: "Write a story.".into(),
        data: json!({ "note": PRIVATE }),
        shape: Shape::Object(vec![field("title", 100)]),
    }
}

fn answer() -> Value {
    json!({"title": "Pay by card"})
}

async fn ask(fake: &Fake) -> Result<Reply, AiError> {
    let cancel = CancellationToken::new();
    run(&fake.host(), &fake.choice(), &job(), &cancel).await
}

#[test]
fn claude_is_the_default_and_others_are_offered_in_order() {
    assert_eq!(Program::ALL[0], Program::Claude);
    for program in Program::ALL {
        assert_eq!(program.next_allowed(&[program]), None);
        assert_eq!(program.next_allowed(&[]), None);
        let next = Program::ALL.into_iter().find(|other| *other != program);
        assert_eq!(program.next_allowed(&Program::ALL), next);
    }
}

#[test]
fn the_text_is_not_in_the_debug_output() {
    let reply = Reply {
        answer: Answer::Raw(PRIVATE.into()),
        left_out: Vec::new(),
    };
    assert!(!format!("{reply:?}").contains(PRIVATE));
    let checked = Answer::Checked(json!(PRIVATE));
    assert!(!format!("{checked:?}").contains(PRIVATE));
}
