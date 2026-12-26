//! Guards the format of the messages between different versions.

#[path = "agent_sample_tests.rs"]
mod agent;
#[path = "post_sample_tests.rs"]
mod post;
#[path = "sprint_sample_tests.rs"]
mod sprint;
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
            | StoryRequest::Edit { .. }
            | StoryRequest::Keep { .. }
            | StoryRequest::Send { .. }
            | StoryRequest::LookAgain { .. }
            | StoryRequest::CreateAnyway { .. }
            | StoryRequest::Drop { .. }
            | StoryRequest::Shown { .. }
            | StoryRequest::SayReady { .. }
            | StoryRequest::Ai(
                AiRequest::Write { .. }
                | AiRequest::Check { .. }
                | AiRequest::Suggest { .. }
                | AiRequest::Reject { .. }
                | AiRequest::Restore { .. }
                | AiRequest::Stop { .. }
                | AiRequest::TakeBack { .. },
            ) => {}
        }
        match answer {
            StoryAnswer::Partly { .. }
            | StoryAnswer::Page(_)
            | StoryAnswer::Kept { .. }
            | StoryAnswer::NeedsAgreement(_)
            | StoryAnswer::NeedsConfirmation(_)
            | StoryAnswer::WouldLose { .. }
            | StoryAnswer::NeedsAiConsent { .. }
            | StoryAnswer::Stays(_)
            | StoryAnswer::AiEnded(_)
            | StoryAnswer::Ideas(_)
            | StoryAnswer::NotSent { .. }
            | StoryAnswer::Done(_)
            | StoryAnswer::Replaced(_)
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
    let _ = |action: Action, outcome: ActionOutcome, block: Block, item: MadeItem| {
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
        match item {
            MadeItem::Pr(_) | MadeItem::Run { .. } | MadeItem::Comment { .. } => {}
        }
        match outcome {
            ActionOutcome::Done(_)
            | ActionOutcome::Replaced { .. }
            | ActionOutcome::Failed(_)
            | ActionOutcome::NeedsConfirmation(_)
            | ActionOutcome::Made { .. }
            | ActionOutcome::Taken { .. }
            | ActionOutcome::NeedsTyped { .. }
            | ActionOutcome::Choose { .. }
            | ActionOutcome::NeedsFields(_)
            | ActionOutcome::Busy(_) => {}
        }
    };
}

fn check_that_the_sample_has_all_drafts() {
    let _ = |draft: DraftRequest| match draft {
        DraftRequest::Read(_)
        | DraftRequest::Note { .. }
        | DraftRequest::Move { .. }
        | DraftRequest::KeepText { .. }
        | DraftRequest::DropText(_) => {}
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
        edits: edits(),
        posts: post::unsent(),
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
        works: Some(work_views()),
        pending: vec![key()],
        putting_back: vec![key()],
        under_way: vec![ItemRef::Pr(pr_id()), ItemRef::Run(7), ItemRef::Story(key())],
        doubts: vec![doubt()],
        ended: vec![Ended {
            id: doubt().id,
            since: at(5),
            is_made: true,
        }],
        texts: vec![kept_text()],
        reviews: vec![review_draft()],
        cancelled: vec![Cancelled {
            repo: "shop/pay".into(),
            run: 7,
            attempt: 2,
            at: at(5),
        }],
        log: [vec![sent_entry(), entry_elsewhere()], log()].concat(),
        synced_at: Some(at(7)),
        problems: vec!["You're offline.".into()],
        pauses: [Some(at(8)), None].map(pause).into(),
        is_cut: true,
    }
}

fn edits() -> Vec<UnsavedEdit> {
    let edit = |number: u32, stage| UnsavedEdit {
        story: IssueId(number.to_string()),
        key: StoryKey(format!("PAY-{number}")),
        title: "Pay by card".into(),
        stage,
        is_on_disk: number != 1,
    };
    vec![
        edit(1, EditStage::Writing),
        edit(2, EditStage::Saving),
        edit(3, EditStage::Unclear),
        edit(4, EditStage::Replaced),
    ]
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
        edited: vec![KnownText {
            file: Uuid::from_u128(4),
            version: 1,
        }],
        edits: Some(key()),
    }
}

fn target() -> AiTarget {
    AiTarget {
        program: "opencode".into(),
        provider: Some("ollama".into()),
        services: vec!["https://ai.example.com (from baseURL)".into()],
    }
}

fn ai_requests() -> [AiRequest; 7] {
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
        AiRequest::Check {
            id,
            story: key(),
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
        StoryRequest::Edit { key: key() },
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
            known: Some(KnownDraft {
                version: id,
                doubt: Some(DraftDoubt::Missing),
            }),
            texts: vec![KnownText {
                file: id,
                version: 1,
            }],
        },
        StoryRequest::Shown { notice: id },
        StoryRequest::SayReady {
            key: key(),
            is_ready: true,
        },
    ];
    let ai = ai_requests().map(StoryRequest::Ai);
    requests.into_iter().chain(ai).collect()
}

fn notice() -> Notice {
    Notice {
        id: Uuid::from_u128(1),
        text: "Somebody saved this too.".into(),
    }
}

fn ideas() -> AiIdeas {
    AiIdeas {
        epic: Some(StoryKey("PAY-9".into())),
        creates: true,
        remark: Some("The backlog couldn't be read.".into()),
        ideas: vec![AiIdea {
            title: "Pay by invoice".into(),
            benefit: "Shops get paid.".into(),
            gap: "There is no invoice.".into(),
            nearest: Some(key()),
            similar: Some("PAY-1 Pay".into()),
            questions: vec!["Still empty: Why.".into()],
        }],
    }
}

fn story_answers() -> [StoryAnswer; 14] {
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
        edit: Some(EditPart {
            key: key(),
            url: "https://example.com/browse/PAY-1".into(),
            locked: [("summary".to_string(), "No.".to_string())].into(),
            held_back: vec!["summary".into()],
            is_changed: true,
            may_arrive: true,
        }),
    };
    let texts = || vec!["Still empty: Why.".to_string()];
    [
        StoryAnswer::Partly {
            page: Box::new(page.clone()),
            replaced: Some(notice()),
        },
        StoryAnswer::Page(Box::new(page)),
        StoryAnswer::Kept {
            id,
            remarks: texts(),
            moved: Some("Why.".into()),
        },
        StoryAnswer::NeedsAgreement(texts()),
        StoryAnswer::NeedsConfirmation("Create it?".into()),
        StoryAnswer::WouldLose {
            question: "Throw it away?".into(),
            yes: Box::new(StoryRequest::Open { id }),
        },
        StoryAnswer::NotSent {
            id,
            why: "No.".into(),
        },
        StoryAnswer::Done("Created PAY-1.".into()),
        StoryAnswer::Failed("No.".into()),
        StoryAnswer::Replaced(notice()),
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
        StoryAnswer::Ideas(ideas()),
    ]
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
            change: 7,
            via: Some("41".into()),
            fields: Vec::new(),
        },
        Action::SkipUndo,
    ]
}

fn undo_offers() -> [ToUi; 2] {
    let offer = UndoOffer {
        change: 7,
        request: 1,
        what: "PAY-1 to Done".into(),
    };
    [Some(offer), None].map(ToUi::CanUndo)
}

fn outcomes() -> Vec<ToUi> {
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
        ActionOutcome::Replaced {
            key: key(),
            notice: notice(),
        },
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
        ActionOutcome::Made {
            text: "Merged.".into(),
            item: None,
            is_whole: true,
        },
        ActionOutcome::Taken {
            text: "GitHub took this.".into(),
            since: at(5),
        },
        ActionOutcome::Busy("Try again.".into()),
        ActionOutcome::Failed("No.".into()),
    ];
    let items = [
        MadeItem::Pr(pr_id()),
        MadeItem::Run {
            repo: "shop/pay".into(),
            id: 7,
        },
        MadeItem::Comment {
            pr: pr_id(),
            id: RemarkId("IC_1".into()),
        },
    ];
    let made = items.map(|item| ActionOutcome::Made {
        text: "Done.".into(),
        item: Some(item),
        is_whole: false,
    });
    let outcomes = outcomes.into_iter().chain(made);
    let outcomes = outcomes.map(|outcome| ToUi::Outcome { id: 1, outcome });
    outcomes.collect()
}

fn deeds_to_do() -> Vec<ToEngine> {
    let consents = consents().into_iter().cycle();
    let does = deeds().into_iter().zip(consents);
    let does = does.map(|(deed, consent)| ToEngine::Do {
        id: 1,
        me: Some(alex().id),
        errand: Box::new(deed.into()),
        consent,
    });
    let whole = [errand(), start_errand()].map(|errand| ToEngine::Do {
        id: 1,
        me: Some(alex().id),
        errand: Box::new(errand),
        consent: Consent::Yes,
    });
    does.chain(whole).collect()
}

fn drafts() -> ([ToEngine; 6], [ToUi; 3]) {
    let drafts = [
        DraftRequest::Read(pr_id()),
        DraftRequest::Note {
            pr: pr_id(),
            head: sha(),
            was: None,
            now: Some(Box::new(review_draft().lines[0].clone())),
        },
        DraftRequest::Note {
            pr: pr_id(),
            head: sha(),
            was: Some(Box::new(review_draft().lines[1].clone())),
            now: None,
        },
        DraftRequest::Move {
            was: Box::new(review_draft()),
            now: Box::new(review_draft()),
        },
        DraftRequest::KeepText {
            text: TextRef {
                id: Uuid::nil(),
                instead: vec![Uuid::nil()],
                notes: review_draft().lost,
            },
            me: Some("101".into()),
            deed: Box::new(kept_text().deed),
        },
        DraftRequest::DropText(Uuid::nil().into()),
    ];
    let drafts = drafts.map(|request| ToEngine::Draft { ask: 1, request });
    let drafted = [
        Ok(Some(Box::new(review_draft()))),
        Ok(None),
        Err("The disk is full.".into()),
    ];
    (drafts, drafted.map(|answer| ToUi::Draft { ask: 1, answer }))
}

#[test]
fn a_changed_format_needs_a_new_protocol_number() {
    check_that_the_sample_has_all_variants();
    check_that_the_sample_has_all_drafts();
    let acts = actions().map(|action| ToEngine::Act {
        id: 1,
        account: Some(account()),
        action,
        confirmed: true,
    });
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
    let (drafts, drafted) = drafts();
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
            json!(sprint::to_engine()),
            json!(looks),
            json!(deeds_to_do()),
            json!(ToEngine::Settle {
                id: doubt().id,
                at: doubt().at,
                is_there: true,
            }),
            json!(work_requests().into_iter().map(|request| ToEngine::Work {
                id: 1,
                request: Box::new(request),
            }).collect::<Vec<_>>()),
            json!(drafts),
            json!(screens),
            json!(ToEngine::Sync),
            json!([Service::Jira, Service::Github].map(ToEngine::LoginChanged)),
            json!([Service::Jira, Service::Github].map(ToEngine::LoggedOut)),
            json!(terminal::to_engine()),
            json!(post::to_engine()),
            json!(agent::to_engine()),
        ],
        "to_ui": [
            json!(ToUi::Snapshot(Box::new(snapshot()))),
            json!(ToUi::Synced(snapshot().ages())),
            json!(outcomes()),
            json!(undo_offers()),
            json!(answers),
            json!(seen),
            json!(drafted),
            json!(terminal::to_ui()),
            json!(story_answers().map(|answer| ToUi::NewStory { ask: 1, answer })),
            json!(post::to_ui()),
            json!(sprint::to_ui()),
            json!(agent::to_ui()),
        ],
    });

    let stored: Value = serde_json::from_str(include_str!("sample.json")).expect("JSON");

    let text = serde_json::to_string_pretty(&now).expect("JSON");
    assert!(now == stored, "{WHAT_TO_DO}\n{text}");
}
