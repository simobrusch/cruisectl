//! Made-up data for the tests of this module.

use jiff::Timestamp;
use uuid::Uuid;

use super::*;
use crate::domain::samples::{columns, status};

pub fn at(second: i64) -> Timestamp {
    Timestamp::from_second(second).expect("valid timestamp")
}

pub fn alex() -> Person {
    person("alex", "Alex")
}

pub fn lena() -> Person {
    person("lena", "Lena")
}

pub fn jonas() -> Person {
    person("jonas", "Jonas")
}

fn person(id: &str, name: &str) -> Person {
    Person {
        id: id.into(),
        name: name.into(),
    }
}

pub fn key(key: &str) -> StoryKey {
    StoryKey(key.into())
}

pub fn pr_id(number: u32) -> PrId {
    PrId {
        repo: "shop/pay".into(),
        number,
    }
}

/// An empty snapshot of Alex with three columns.
pub fn snapshot() -> Snapshot {
    Snapshot {
        account: None,
        revision: 1,
        demo: true,
        me: alex(),
        board: BoardKind::Sprints,
        sprints: Vec::new(),
        columns: columns(&["To Do", "In Progress", "Done"]),
        stories: Vec::new(),
        unsaved: Vec::new(),
        elsewhere: 0,
        denied: Vec::new(),
        prs: Vec::new(),
        runs: Vec::new(),
        sessions: Vec::new(),
        shells: Vec::new(),
        pending: Vec::new(),
        putting_back: Vec::new(),
        log: Vec::new(),
        synced_at: None,
        problems: Vec::new(),
        pauses: Vec::new(),
    }
}

/// An unstarted story of Alex.
pub fn story(name: &str) -> Story {
    Story {
        id: IssueId(format!("id of {name}")),
        key: key(name),
        title: "Pay by card".into(),
        kind: "Story".into(),
        status: status("To Do"),
        epic: None,
        sub_task_of: None,
        assignee: Some(alex()),
        points: Some(3.0),
        sprint: None,
        rank: 1,
        description: String::new(),
        criteria: Vec::new(),
        comments: Vec::new(),
        readiness: Readiness::Unknown,
    }
}

pub fn started(name: &str) -> Story {
    Story {
        status: status("In Progress"),
        ..story(name)
    }
}

/// An open pull request of Alex without reviewers or comments.
pub fn pr(number: u32) -> Pr {
    Pr {
        id: pr_id(number),
        story: None,
        title: "Add card form".into(),
        branch: format!("feat/card-{number}"),
        author: alex(),
        draft: false,
        merged: false,
        reviewers: Vec::new(),
        comments: Vec::new(),
        files: Vec::new(),
        updated: at(1),
    }
}

pub fn review(person: Person, asked: i64) -> Review {
    Review {
        person,
        verdict: Verdict::Waiting,
        asked: at(asked),
    }
}

pub fn comment(author: Person, second: i64) -> Comment {
    Comment {
        author,
        from_ai: false,
        at: at(second),
        text: "Please rename this.".into(),
        place: None,
        resolved: false,
    }
}

pub fn run(id: u64, state: RunState) -> Run {
    Run {
        id,
        repo: "shop/pay".into(),
        workflow: "deploy".into(),
        branch: "main".into(),
        pr: None,
        state,
        jobs: Vec::new(),
        at: at(1),
        log_excerpt: String::new(),
    }
}

pub fn session(story: &str, state: SessionState, since: i64) -> Session {
    Session {
        id: Uuid::new_v4(),
        account: None,
        story: key(story),
        repo: "shop/pay".into(),
        agent: "claude".into(),
        state,
        since: at(since),
        output: String::new(),
        notes: Vec::new(),
        can_resume: false,
    }
}
