//! Guards the format of the messages between different versions.

#[path = "terminal_sample_tests.rs"]
mod terminal;

use serde_json::{Value, json};
use uuid::Uuid;

use super::*;
use crate::domain::samples::*;
use crate::domain::*;

const WHAT_TO_DO: &str = "The format of the messages changed, so other versions no longer \
    understand them. Raise PROTOCOL by one in src/protocol.rs, then replace \
    src/protocol/sample.json with this:";

/// Fails to compile when a variant is added. Then add it to the sample too.
fn check_that_the_sample_has_all_variants() {
    let _ = |request: StoryRequest, answer: StoryAnswer, stage: UnsavedStage, kind: FormKind| {
        match request {
            StoryRequest::Start { .. }
            | StoryRequest::Kind { .. }
            | StoryRequest::Open { .. }
            | StoryRequest::Keep { .. }
            | StoryRequest::Send { .. }
            | StoryRequest::LookAgain { .. }
            | StoryRequest::CreateAnyway { .. }
            | StoryRequest::Drop { .. }
            | StoryRequest::Ai(
                AiRequest::Write { .. }
                | AiRequest::Suggest { .. }
                | AiRequest::Reject { .. }
                | AiRequest::Restore { .. }
                | AiRequest::Stop { .. }
                | AiRequest::TakeBack { .. },
            ) => {}
        }
        match answer {
            StoryAnswer::Page(_)
            | StoryAnswer::Kept { .. }
            | StoryAnswer::NeedsAgreement(_)
            | StoryAnswer::NeedsConfirmation(_)
            | StoryAnswer::NeedsAiConsent { .. }
            | StoryAnswer::Stays(_)
            | StoryAnswer::AiEnded(_)
            | StoryAnswer::Ideas(_)
            | StoryAnswer::NotSent { .. }
            | StoryAnswer::Done(_)
            | StoryAnswer::Failed(_) => {}
        }
        match stage {
            UnsavedStage::Writing
            | UnsavedStage::AiWrites(_)
            | UnsavedStage::AiStopped(_)
            | UnsavedStage::Saving
            | UnsavedStage::Unclear
            | UnsavedStage::NotFound
            | UnsavedStage::Refused(_)
            | UnsavedStage::Created(_) => {}
        }
        match kind {
            FormKind::Text
            | FormKind::LongText
            | FormKind::Number
            | FormKind::Date
            | FormKind::One(_)
            | FormKind::Many(_)
            | FormKind::Person(_)
            | FormKind::Labels
            | FormKind::Parent => {}
        }
    };
    let _ = |request: SprintRequest, answer: SprintAnswer, state: SprintState| {
        match request {
            SprintRequest::Create { .. }
            | SprintRequest::BeforeStart { .. }
            | SprintRequest::Start { .. }
            | SprintRequest::BeforeEnd { .. }
            | SprintRequest::Complete { .. } => {}
        }
        match answer {
            SprintAnswer::Start { .. }
            | SprintAnswer::End { .. }
            | SprintAnswer::NeedsConfirmation { .. }
            | SprintAnswer::Done(_)
            | SprintAnswer::Failed(_) => {}
        }
        match state {
            SprintState::Future | SprintState::Active | SprintState::Closed => {}
        }
    };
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
            | ActionOutcome::NeedsTyped { .. }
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
        unsaved: unsaved(),
        elsewhere: 1,
        denied: [Right::Move, Right::Rank, Right::Plan, Right::Sprints]
            .map(|right| Denied {
                project: "PAY".into(),
                right,
            })
            .into(),
        github_me: Some(alex()),
        repos: repos(),
        prs: prs(),
        runs: runs(),
        sessions: sessions(),
        shells: vec![shell()],
        pending: vec![key()],
        putting_back: vec![key()],
        under_way: vec![ItemRef::Pr(pr_id()), ItemRef::Run(7), ItemRef::Story(key())],
        log: [vec![sent_entry(), entry_elsewhere()], log()].concat(),
        synced_at: Some(at(7)),
        problems: vec!["You're offline.".into()],
        pauses: [Some(at(8)), None].map(pause).into(),
    }
}

fn unsaved() -> Vec<Unsaved> {
    let stages = [
        UnsavedStage::Writing,
        UnsavedStage::AiWrites("Claude Code".into()),
        UnsavedStage::AiStopped("No.".into()),
        UnsavedStage::Saving,
        UnsavedStage::Unclear,
        UnsavedStage::NotFound,
        UnsavedStage::Refused("No.".into()),
        UnsavedStage::Created(key()),
    ];
    let story = |stage| Unsaved {
        id: Uuid::from_u128(1),
        project: "PAY".into(),
        kind: "Story".into(),
        title: "Pay by card".into(),
        sprint: Some(1),
        estimate: Some(2.5),
        stage,
        is_on_disk: true,
        sought_until: Some(at(8)),
    };
    stages.map(story).into()
}

fn input() -> StoryInput {
    StoryInput {
        project: "PAY".into(),
        kind: "Story".into(),
        title: "Pay by card".into(),
        text: "## Why".into(),
        fields: [("labels".to_string(), json!(["cards"]))].into(),
        estimate: Some(2.5),
        sprint: Some(1),
    }
}

fn typing() -> Typing {
    Typing {
        seen: vec![Uuid::from_u128(2)],
        now: Uuid::from_u128(3),
        edited: vec![Uuid::from_u128(4)],
    }
}

fn target() -> AiTarget {
    AiTarget {
        program: "opencode".into(),
        provider: Some("ollama".into()),
        services: vec!["https://ai.example.com (from baseURL)".into()],
    }
}

fn ai_requests() -> [AiRequest; 6] {
    let id = Uuid::from_u128(1);
    [
        AiRequest::Write {
            notes: vec![AiNote {
                id,
                text: "Pay by card".into(),
                epic: Some(StoryKey("PAY-9".into())),
            }],
            is_other_way: true,
            agreed: Some(target()),
        },
        AiRequest::Suggest {
            id,
            epic: Some(StoryKey("PAY-9".into())),
            agreed: Some(target()),
        },
        AiRequest::Reject {
            title: "Pay by card".into(),
        },
        AiRequest::Restore {
            title: "Pay by card".into(),
        },
        AiRequest::Stop { id },
        AiRequest::TakeBack {
            id,
            confirmed: true,
        },
    ]
}

fn story_requests() -> Vec<StoryRequest> {
    let id = Uuid::from_u128(1);
    let input = input();
    let requests = [
        StoryRequest::Start { sprint: Some(1) },
        StoryRequest::Kind {
            id,
            typing: typing(),
            input: input.clone(),
            kind: "Bug".into(),
        },
        StoryRequest::Open { id },
        StoryRequest::Keep {
            id,
            typing: typing(),
            input: input.clone(),
        },
        StoryRequest::Send {
            id,
            typing: typing(),
            input,
            agreed: true,
            confirmed: false,
        },
        StoryRequest::LookAgain { id },
        StoryRequest::CreateAnyway {
            id,
            confirmed: true,
        },
        StoryRequest::Drop {
            id,
            seen: Some(vec![id]),
            confirmed: true,
        },
    ];
    let ai = ai_requests().map(StoryRequest::Ai);
    requests.into_iter().chain(ai).collect()
}

fn story_answers() -> [StoryAnswer; 11] {
    let id = Uuid::from_u128(1);
    let options = || {
        vec![Choice {
            via: "1".into(),
            label: "Cards".into(),
        }]
    };
    let kinds = [
        FormKind::Text,
        FormKind::LongText,
        FormKind::Number,
        FormKind::Date,
        FormKind::One(options()),
        FormKind::Many(options()),
        FormKind::Person(options()),
        FormKind::Labels,
        FormKind::Parent,
    ];
    let field = |kind| FormField {
        id: "customfield_1".into(),
        name: "Team".into(),
        kind,
        is_required: true,
    };
    let form = StoryForm {
        project: "PAY".into(),
        kinds: vec!["Story".into()],
        kind: "Story".into(),
        fields: kinds.map(field).into(),
        cannot: vec!["Region".into()],
        text: Some("## Why".into()),
        has_estimate: true,
    };
    let page = StoryPage {
        id,
        version: Uuid::from_u128(2),
        form,
        input: input(),
        notes: vec!["A note.".into()],
        found: Some(FoundText {
            file: Uuid::from_u128(4),
            field: Some("customfield_1".into()),
            text: "Found".into(),
        }),
    };
    let texts = || vec!["Still empty: Why.".to_string()];
    [
        StoryAnswer::Page(Box::new(page)),
        StoryAnswer::Kept {
            id,
            remarks: texts(),
            moved: Some("Why.".into()),
        },
        StoryAnswer::NeedsAgreement(texts()),
        StoryAnswer::NeedsConfirmation("Create it?".into()),
        StoryAnswer::NotSent {
            id,
            why: "No.".into(),
        },
        StoryAnswer::Done("Created PAY-1.".into()),
        StoryAnswer::Failed("No.".into()),
        StoryAnswer::NeedsAiConsent {
            question: "May it?".into(),
            target: Box::new(target()),
            unsaved: vec![id],
        },
        StoryAnswer::AiEnded(AiResult {
            made: vec![AiStory { id, key: key() }],
            text: "Created PAY-1.".into(),
            is_ok: true,
            unsaved: vec![id],
        }),
        StoryAnswer::Stays("Somebody changed it.".into()),
        StoryAnswer::Ideas(AiIdeas {
            epic: Some(StoryKey("PAY-9".into())),
            creates: true,
            remark: Some("The backlog couldn't be read.".into()),
            ideas: vec![AiIdea {
                title: "Pay by invoice".into(),
                benefit: "Shops get paid.".into(),
                gap: "There is no invoice.".into(),
                nearest: Some(key()),
                similar: Some("PAY-1 Pay".into()),
                questions: texts(),
            }],
        }),
    ]
}

fn sprint_report() -> SprintReport {
    let item = |id: &str, sub_task_of: Option<&str>| SprintItem {
        id: IssueId(id.into()),
        key: key(),
        title: "Pay by card".into(),
        is_done: false,
        sub_task_of: sub_task_of.map(|parent| StoryKey(parent.into())),
        is_on_board: sub_task_of.is_some(),
    };
    SprintReport {
        sprint: sprint_facts(),
        done: 2,
        open: vec![item("1", None)],
        elsewhere: vec![item("2", None)],
        blocking: vec![item("3", Some("4"))],
    }
}

fn sprint_requests() -> [SprintRequest; 5] {
    let goal = || "Pay in one step".to_string();
    [
        SprintRequest::Create {
            name: "Sprint 44".into(),
            goal: goal(),
        },
        SprintRequest::BeforeStart { sprint: 1 },
        SprintRequest::Start {
            seen: sprint_facts(),
            goal: goal(),
            starts: at(7),
            ends: at(8),
            agreed: Some(vec![1]),
        },
        SprintRequest::BeforeEnd { sprint: 1 },
        SprintRequest::Complete {
            seen: sprint_report(),
            to: Some(2),
            typed: "Sprint 42".into(),
        },
    ]
}

fn sprint_answers() -> Vec<SprintAnswer> {
    let states = [
        SprintState::Future,
        SprintState::Active,
        SprintState::Closed,
    ];
    let starts = states.map(|state| SprintAnswer::Start {
        sprint: SprintFacts {
            state,
            ..sprint_facts()
        },
        active: vec!["Sprint 41".into()],
    });
    let others = [
        SprintAnswer::End {
            report: sprint_report(),
            note: Some("It changed.".into()),
        },
        SprintAnswer::NeedsConfirmation {
            question: "Start it?".into(),
            active: vec![1],
        },
        SprintAnswer::Done("Started Sprint 42.".into()),
        SprintAnswer::Failed("No.".into()),
    ];
    starts.into_iter().chain(others).collect()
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
        ActionOutcome::NeedsTyped {
            question: "Go to production?".into(),
            word: "production".into(),
        },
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
    let consents = consents().into_iter().cycle();
    let does = deeds().into_iter().zip(consents);
    let does = does.map(|(deed, consent)| ToEngine::Do {
        id: 1,
        me: Some(alex().id),
        deed,
        consent,
    });
    let does: Vec<_> = does.collect();
    let screens = [Some(ItemRef::Pr(pr_id())), None].map(ToEngine::OnScreen);
    let look = |at| ToEngine::Look { ask: 1, at };
    let looks: Vec<_> = subjects().into_iter().map(look).collect();
    let contents = contents().into_iter().map(|content| Ok(Box::new(content)));
    let contents = contents.chain([Err("You're offline.".into())]);
    let seen = contents.map(|answer| ToUi::Look {
        ask: 1,
        at: Subject::Talk(pr_id()),
        answer,
    });
    let seen: Vec<_> = seen.collect();
    let now = json!({
        "protocol": PROTOCOL,
        "to_engine": [
            json!(acts),
            json!(ask),
            json!(story_requests().into_iter().map(|request| ToEngine::NewStory {
                ask: 1,
                account: Some(account()),
                request: Box::new(request),
            }).collect::<Vec<_>>()),
            json!(sprint_requests().map(|request| ToEngine::Sprint {
                ask: 1,
                account: Some(account()),
                request: Box::new(request),
            })),
            json!(looks),
            json!(does),
            json!(screens),
            json!(ToEngine::Sync),
            json!([Service::Jira, Service::Github].map(ToEngine::LoginChanged)),
            json!([Service::Jira, Service::Github].map(ToEngine::LoggedOut)),
            json!(terminal::to_engine()),
        ],
        "to_ui": [
            json!(ToUi::Snapshot(Box::new(snapshot()))),
            json!(ToUi::Synced(snapshot().ages())),
            json!(outcomes),
            json!(answers),
            json!(seen),
            json!(terminal::to_ui()),
            json!(story_answers().map(|answer| ToUi::NewStory { ask: 1, answer })),
            json!(
                sprint_answers()
                    .into_iter()
                    .map(|answer| ToUi::Sprint { ask: 1, answer })
                    .collect::<Vec<_>>()
            ),
        ],
    });

    let stored: Value = serde_json::from_str(include_str!("sample.json")).expect("JSON");

    let text = serde_json::to_string_pretty(&now).expect("JSON");
    assert!(now == stored, "{WHAT_TO_DO}\n{text}");
}
