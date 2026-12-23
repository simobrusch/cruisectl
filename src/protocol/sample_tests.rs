//! Guards the format of the messages between different versions.

#[path = "terminal_sample_tests.rs"]
mod terminal;

use serde_json::{Value, json};

use super::*;
use crate::domain::samples::*;
use crate::domain::*;

const WHAT_TO_DO: &str = "The format of the messages changed, so other versions no longer \
    understand them. Raise PROTOCOL by one in src/protocol.rs, then replace \
    src/protocol/sample.json with this:";

/// Fails to compile when a variant is added. Then add it to the sample too.
fn check_that_the_sample_has_all_variants() {
    let _ = |action: Action, outcome: ActionOutcome, block: Block| {
        match block {
            Block::Paragraph(_)
            | Block::Heading(..)
            | Block::Item { .. }
            | Block::Code { .. }
            | Block::Quote(_)
            | Block::Table(_)
            | Block::Expand { .. }
            | Block::Panel { .. }
            | Block::Rule
            | Block::Unknown(_)
            | Block::Label(_) => {}
        }
        match action {
            Action::MoveStory { .. }
            | Action::Rank { .. }
            | Action::SetSprint { .. }
            | Action::Undo { .. }
            | Action::SkipUndo => {}
        }
        match outcome {
            ActionOutcome::Done(_)
            | ActionOutcome::Failed(_)
            | ActionOutcome::NeedsConfirmation(_)
            | ActionOutcome::Choose { .. }
            | ActionOutcome::NeedsFields(_)
            | ActionOutcome::Busy(_) => {}
        }
    };
}

fn snapshot() -> Snapshot {
    Snapshot {
        revision: 3,
        demo: true,
        account: Some(account()),
        me: alex(),
        board: BoardKind::Columns,
        sprints: vec![sprint()],
        columns: vec![
            column("To Do", &["To Do"]),
            column("Closed", &["Done", "Released"]),
        ],
        stories: stories(),
        denied: [Right::Move, Right::Rank, Right::Plan]
            .map(|right| Denied {
                project: "PAY".into(),
                right,
            })
            .into(),
        prs: vec![pr()],
        runs: vec![run()],
        sessions: sessions(),
        shells: vec![shell()],
        pending: vec![key()],
        putting_back: vec![key()],
        log: [vec![sent_entry(), entry_elsewhere()], log()].concat(),
        synced_at: Some(at(7)),
        problems: vec!["You're offline.".into()],
        pauses: [Some(at(8)), None].map(pause).into(),
    }
}

fn actions() -> [Action; 5] {
    [
        Action::MoveStory {
            key: key(),
            to: status("Done").id,
            via: Some("31".into()),
            fields: vec![FieldAnswer {
                id: "resolution".into(),
                value: "1".into(),
            }],
        },
        Action::Rank {
            key: key(),
            before: Some(StoryKey("PAY-2".into())),
        },
        Action::SetSprint {
            keys: vec![key()],
            sprint: Some(1),
        },
        Action::Undo {
            via: Some("41".into()),
            fields: Vec::new(),
        },
        Action::SkipUndo,
    ]
}

#[test]
fn a_changed_format_needs_a_new_protocol_number() {
    check_that_the_sample_has_all_variants();
    let acts = actions().map(|action| ToEngine::Act {
        id: 1,
        account: Some(account()),
        action,
        confirmed: true,
    });
    let option = Choice {
        via: "31".into(),
        label: "Approve".into(),
    };
    let field = FieldAsk {
        id: "resolution".into(),
        name: "Resolution".into(),
        options: vec![option.clone()],
    };
    let outcomes = [
        ActionOutcome::Done("Moved.".into()),
        ActionOutcome::NeedsConfirmation("Move it?".into()),
        ActionOutcome::Choose {
            question: "Which way?".into(),
            options: vec![option],
        },
        ActionOutcome::NeedsFields(vec![field]),
        ActionOutcome::Busy("Try again.".into()),
        ActionOutcome::Failed("No.".into()),
    ];
    let outcomes = outcomes.map(|outcome| ToUi::Outcome { id: 1, outcome });
    let answers = [
        Ok(Box::new(details())),
        Err(Unread::for_now("You're offline.")),
    ];
    let answers = answers.map(|answer| ToUi::Details {
        ask: 1,
        key: key(),
        answer,
    });
    let ask = ToEngine::Details {
        ask: 1,
        key: key(),
        known_comments: Some(4),
    };
    let now = json!({
        "protocol": PROTOCOL,
        "to_engine": [
            json!(acts),
            json!(ask),
            json!(ToEngine::Sync),
            json!(ToEngine::LoginChanged),
            json!(ToEngine::LoggedOut),
            json!(terminal::to_engine()),
        ],
        "to_ui": [
            json!(ToUi::Snapshot(Box::new(snapshot()))),
            json!(ToUi::Synced { at: at(9) }),
            json!(outcomes),
            json!(answers),
            json!(terminal::to_ui()),
        ],
    });

    let stored: Value = serde_json::from_str(include_str!("sample.json")).expect("JSON");

    let text = serde_json::to_string_pretty(&now).expect("JSON");
    assert!(now == stored, "{WHAT_TO_DO}\n{text}");
}
