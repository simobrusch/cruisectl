//! Guards the format of the messages between different versions.

use serde_json::{Value, json};

use super::*;
use crate::domain::samples::*;
use crate::domain::*;

const WHAT_TO_DO: &str = "The format of the messages changed, so other versions no longer \
    understand them. Raise PROTOCOL by one in src/protocol.rs, then replace \
    src/protocol/sample.json with this:";

/// Fails to compile when a variant is added. Then add it to the sample too.
fn check_that_the_sample_has_all_variants() {
    let _ = |action: Action, outcome: ActionOutcome| {
        match action {
            Action::MoveStory { .. }
            | Action::Rank { .. }
            | Action::SetSprint { .. }
            | Action::Undo => {}
        }
        match outcome {
            ActionOutcome::Done(_)
            | ActionOutcome::Failed(_)
            | ActionOutcome::NeedsConfirmation(_) => {}
        }
    };
}

fn snapshot() -> Snapshot {
    Snapshot {
        revision: 3,
        demo: true,
        me: alex(),
        sprints: vec![sprint()],
        columns: vec!["To Do".into(), "Done".into()],
        stories: stories(),
        prs: vec![pr()],
        runs: vec![run()],
        sessions: sessions(),
        pending: vec![key()],
        log: log(),
        synced_at: Some(at(7)),
        problems: vec!["You're offline.".into()],
    }
}

fn actions() -> [Action; 4] {
    [
        Action::MoveStory {
            key: key(),
            to: "Done".into(),
        },
        Action::Rank {
            key: key(),
            before: Some(StoryKey("PAY-2".into())),
        },
        Action::SetSprint {
            keys: vec![key()],
            sprint: Some(1),
        },
        Action::Undo,
    ]
}

#[test]
fn a_changed_format_needs_a_new_protocol_number() {
    check_that_the_sample_has_all_variants();
    let acts = actions().map(|action| ToEngine::Act {
        id: 1,
        action,
        confirmed: true,
    });
    let outcomes = [
        ActionOutcome::Done("Moved.".into()),
        ActionOutcome::NeedsConfirmation("Move it?".into()),
        ActionOutcome::Failed("No.".into()),
    ];
    let outcomes = outcomes.map(|outcome| ToUi::Outcome { id: 1, outcome });
    let now = json!({
        "protocol": PROTOCOL,
        "to_engine": [json!(acts), json!(ToEngine::Sync)],
        "to_ui": [json!(ToUi::Snapshot(Box::new(snapshot()))), json!(outcomes)],
    });

    let stored: Value = serde_json::from_str(include_str!("sample.json")).expect("JSON");

    let text = serde_json::to_string_pretty(&now).expect("JSON");
    assert!(now == stored, "{WHAT_TO_DO}\n{text}");
}
