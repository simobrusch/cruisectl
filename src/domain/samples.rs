//! One value of every type that is saved or sent, with every variant. The guards
//! of both formats use them.

use jiff::civil::date;
use uuid::Uuid;

use super::*;
use crate::store::{Program, SavedSession};

/// Fails to compile when a variant is added. Then add it below, and also to the
/// samples of the messages and of the saved rows.
const _: fn(SessionState, Readiness, Verdict, RunState, Actor, Stage) =
    |session, readiness, verdict, run, actor, stage| {
        match session {
            SessionState::Working
            | SessionState::Running { .. }
            | SessionState::Waiting(_)
            | SessionState::Ended(How::Stopped | How::EngineStopped | How::EngineLost)
            | SessionState::Finished
            | SessionState::Failed(_)
            | SessionState::Stalled => {}
        }
        match readiness {
            Readiness::Unknown
            | Readiness::Ready
            | Readiness::Unclear(_)
            | Readiness::TooBig(_) => {}
        }
        match verdict {
            Verdict::Waiting | Verdict::Approved | Verdict::ChangesRequested => {}
        }
        match run {
            RunState::Queued
            | RunState::Running
            | RunState::Passed
            | RunState::Failed
            | RunState::WaitingForApproval
            | RunState::Cancelled => {}
        }
        match stage {
            Stage::Sent | Stage::Finished => {}
        }
        match actor {
            Actor::Me | Actor::Engine | Actor::Agent(_) => {}
        }
    };

pub fn at(second: i64) -> jiff::Timestamp {
    jiff::Timestamp::from_second(second).expect("valid")
}

pub fn alex() -> Person {
    Person {
        id: "a1".into(),
        name: "Alex".into(),
    }
}

pub fn pause(until: Option<jiff::Timestamp>) -> Pause {
    Pause {
        service: "Jira".into(),
        is_shortened: until.is_some(),
        until,
    }
}

pub fn key() -> StoryKey {
    StoryKey("PAY-1".into())
}

/// The demo and the tests derive the ID of a status from its name.
pub fn status(name: &str) -> Status {
    Status {
        id: StatusId(name.to_lowercase().replace(' ', "-")),
        name: name.into(),
    }
}

pub fn column(name: &str, statuses: &[&str]) -> Column {
    Column {
        name: name.into(),
        statuses: statuses.iter().map(|name| status(name).id).collect(),
    }
}

/// Columns that each have one status of the same name.
pub fn columns(names: &[&str]) -> Vec<Column> {
    names.iter().map(|name| column(name, &[name])).collect()
}

pub fn pr_id() -> PrId {
    PrId {
        repo: "shop/pay".into(),
        number: 12,
    }
}

pub fn comment() -> Comment {
    Comment {
        author: alex(),
        from_ai: false,
        at: at(1),
        text: "Please rename this.".into(),
        place: Some("src/card.rs:3".into()),
        resolved: true,
    }
}

pub fn stories() -> Vec<Story> {
    let readiness = [
        Readiness::Unknown,
        Readiness::Ready,
        Readiness::Unclear("No goal.".into()),
        Readiness::TooBig("Split it.".into()),
    ];
    let story = |readiness| Story {
        id: IssueId("10001".into()),
        key: key(),
        title: "Pay by card".into(),
        kind: "Story".into(),
        status: status("To Do"),
        epic: Some(StoryKey("PAY-9".into())),
        sub_task_of: None,
        assignee: Some(alex()),
        points: Some(1.5),
        sprint: Some(1),
        rank: 1,
        description: "Cards".into(),
        criteria: vec!["Visa works".into()],
        comments: vec![comment()],
        readiness,
    };
    readiness.map(story).into()
}

pub fn pr() -> Pr {
    let verdicts = [
        Verdict::Waiting,
        Verdict::Approved,
        Verdict::ChangesRequested,
    ];
    let review = |verdict| Review {
        person: alex(),
        verdict,
        asked: at(2),
    };
    let file = FileChange {
        path: "src/card.rs".into(),
        added: 2,
        removed: 1,
        patch: "+a".into(),
    };
    Pr {
        id: pr_id(),
        story: Some(key()),
        title: "Add card form".into(),
        branch: "feat/card".into(),
        author: alex(),
        draft: true,
        merged: false,
        reviewers: verdicts.map(review).into(),
        comments: vec![comment()],
        files: vec![file],
        updated: at(3),
    }
}

pub fn run() -> Run {
    let states = [
        RunState::Queued,
        RunState::Running,
        RunState::Passed,
        RunState::Failed,
        RunState::WaitingForApproval,
        RunState::Cancelled,
    ];
    let job = |state| Job {
        name: "build".into(),
        state,
        seconds: Some(40),
    };
    Run {
        id: 7,
        repo: "shop/pay".into(),
        workflow: "deploy".into(),
        branch: "main".into(),
        pr: Some(pr_id()),
        state: RunState::Failed,
        jobs: states.map(job).into(),
        at: at(4),
        log_excerpt: "error".into(),
    }
}

pub fn sessions() -> Vec<Session> {
    let wants = [
        Wants::Unknown,
        Wants::Permission,
        Wants::Answer,
        Wants::Login,
        Wants::Turn,
    ];
    let waiting = wants.map(|wants| {
        SessionState::Waiting(Why {
            wants,
            text: "Which one?".into(),
        })
    });
    let ends = [How::Stopped, How::EngineStopped, How::EngineLost].map(SessionState::Ended);
    let others = [
        SessionState::Running { quiet_since: None },
        SessionState::Running {
            quiet_since: Some(at(4)),
        },
        SessionState::Working,
        SessionState::Finished,
        SessionState::Failed("No access.".into()),
        SessionState::Stalled,
    ];
    let session = |state| Session {
        id: Uuid::from_u128(1),
        account: Some(account()),
        story: key(),
        repo: "shop/pay".into(),
        agent: "claude".into(),
        state,
        since: at(5),
        output: "Done".into(),
        notes: vec!["It got no login.".into()],
        can_resume: true,
    };
    let states = others.into_iter().chain(waiting).chain(ends);
    states.map(session).collect()
}

/// As they are saved.
pub fn saved_sessions() -> Vec<SavedSession> {
    let agent = Program::Agent {
        agent: "claude".into(),
        story: key(),
        repo: "shop/pay".into(),
    };
    let states = sessions().into_iter().map(|session| session.state);
    let programs = [agent, Program::Shell].into_iter().cycle();
    let session = |(state, program)| SavedSession {
        id: Uuid::from_u128(3),
        account: (program != Program::Shell).then(account),
        conversation: (program != Program::Shell).then(|| "a1".into()),
        program,
        folder: "/home/alex/pay".into(),
        state,
        since: at(5),
        notes: vec!["It got no login.".into()],
    };
    states.zip(programs).map(session).collect()
}

pub fn shell() -> Shell {
    Shell {
        id: Uuid::from_u128(2),
        folder: "/home/alex/pay".into(),
        state: SessionState::Working,
        since: at(5),
        notes: vec!["Something still runs.".into()],
    }
}

/// Entries as the first versions wrote them.
pub fn log() -> Vec<LogEntry> {
    let entry = |actor| LogEntry {
        at: at(6),
        actor,
        what: "moved".into(),
        target: Some("PAY-1".into()),
        result: "ok".into(),
        id: None,
        stage: Stage::Finished,
        site: None,
    };
    [Actor::Me, Actor::Engine, Actor::Agent("claude".into())]
        .map(entry)
        .into()
}

/// An action that is on its way.
pub fn sent_entry() -> LogEntry {
    LogEntry {
        result: String::new(),
        id: Some(Uuid::from_u128(7)),
        stage: Stage::Sent,
        ..log()[0].clone()
    }
}

/// An action from before the account changed.
pub fn entry_elsewhere() -> LogEntry {
    LogEntry {
        site: Some("other.atlassian.net".into()),
        ..log()[0].clone()
    }
}

pub fn account() -> JiraAccount {
    JiraAccount {
        site: "example.atlassian.net".into(),
        email: "alex@example.com".into(),
        board: 7,
    }
}

pub fn sprint() -> Sprint {
    Sprint {
        id: 1,
        name: "Sprint 1".into(),
        goal: "Cards".into(),
        ends: Some(date(2026, 12, 31)),
        active: true,
    }
}

fn text(text: &str) -> Span {
    Span {
        text: text.into(),
        ..Span::default()
    }
}

/// One block of every kind.
pub fn blocks() -> Vec<Block> {
    let styled = Span {
        text: "the docs".into(),
        bold: true,
        italic: true,
        code: true,
        strike: true,
        link: Some("https://docs.example/cards".into()),
        kind: super::SpanKind::Text,
    };
    vec![
        Block::Heading(2, vec![text("Goal")]),
        Block::Paragraph(vec![text("See "), styled]),
        Block::Item {
            depth: 1,
            marker: "•".into(),
            spans: vec![text("Visa")],
        },
        Block::Code {
            language: Some("rust".into()),
            text: "let a = 1;".into(),
        },
        Block::Quote(vec![Block::Paragraph(vec![text("Hurry")])]),
        Block::Table(vec![vec![vec![text("Card")], Vec::new()]]),
        Block::Expand {
            title: "More".into(),
            blocks: vec![Block::Rule],
        },
        Block::Panel {
            kind: "warning".into(),
            blocks: vec![Block::Rule],
        },
        Block::Rule,
        Block::Unknown("A chart".into()),
        Block::Label("[picture]".into()),
    ]
}

pub fn details() -> StoryDetails {
    let linked = |relation: &str| Linked {
        relation: relation.into(),
        key: StoryKey("PAY-2".into()),
        title: "Pay by invoice".into(),
        status: "To Do".into(),
    };
    StoryDetails {
        key: key(),
        description: blocks(),
        criteria: vec!["Visa works".into()],
        comments: vec![RichComment {
            id: "10001".into(),
            author: alex(),
            at: at(8),
            text: vec![Block::Paragraph(vec![text("Done?")])],
        }],
        older_comments: 3,
        comment_total: 4,
        comments_problem: Some("You're offline.".into()),
        subtasks: vec![linked("")],
        links: vec![linked("blocks")],
        attachments: vec![Attachment {
            name: "form.png".into(),
            size: 2048,
        }],
        url: "https://shop.example/browse/PAY-1".into(),
    }
}
