//! Made-up data for the tests of this module.

use jiff::Timestamp;
use uuid::Uuid;

use super::work::{Phase, Spent, WorkId, WorkView};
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
        github_me: None,
        board: BoardKind::Sprints,
        sprints: Vec::new(),
        columns: columns(&["To Do", "In Progress", "Done"]),
        stories: Vec::new(),
        unsaved: Vec::new(),
        edits: Vec::new(),
        posts: Vec::new(),
        elsewhere: 0,
        denied: Vec::new(),
        repos: Vec::new(),
        prs: Vec::new(),
        runs: Vec::new(),
        sessions: Vec::new(),
        shells: Vec::new(),
        works: Some(Vec::new()),
        pending: Vec::new(),
        putting_back: Vec::new(),
        under_way: Vec::new(),
        doubts: Vec::new(),
        texts: Vec::new(),
        reviews: Vec::new(),
        cancelled: Vec::new(),
        ended: Vec::new(),
        is_cut: false,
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

/// An open pull request of Alex that nothing is known about but its names.
pub fn pr(number: u32) -> Pr {
    Pr {
        id: pr_id(number),
        url: format!("https://github.com/shop/pay/pull/{number}"),
        story: None,
        link: Link::None,
        also: Vec::new(),
        title: "Add card form".into(),
        branch: format!("feat/card-{number}"),
        head: Sha(format!("c0{number}")),
        base: "main".into(),
        author: alex(),
        draft: false,
        state: PrState::Open,
        reviewers: Vec::new(),
        checks: Vec::new(),
        clean: Cleanliness::Unknown(vec![Gap::NotReadYet]),
        merge: MergeState::Unknown(vec![Gap::NotReadYet]),
        remarks: None,
        open_threads: None,
        resolved: Vec::new(),
        repeats: Vec::new(),
        updated: at(1),
    }
}

/// An open remark of a person.
pub fn remark(author: Person, second: i64) -> RemarkHead {
    RemarkHead {
        id: RemarkId(format!("{} {second}", author.id)),
        author,
        from_ai: false,
        kind: RemarkKind::Thread,
        at: at(second),
        place: None,
        open: true,
        edited: None,
        thread: None,
    }
}

pub fn review(person: Person, asked: i64) -> Review {
    Review {
        person,
        is_team: false,
        verdict: Verdict::Waiting,
        asked: Some(at(asked)),
        commit: None,
        ai: None,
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
        attempt: 1,
        repo: "shop/pay".into(),
        workflow: "deploy".into(),
        series: "1".into(),
        branch: "main".into(),
        head: Sha("c0".into()),
        event: "push".into(),
        url: format!("https://github.com/shop/pay/actions/runs/{id}"),
        pr: None,
        state,
        jobs: None,
        at: at(1),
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

/// A work on the story since this second.
pub fn work(story: &str, phase: Phase, since: i64) -> WorkView {
    WorkView {
        id: WorkId(Uuid::from_u128(1)),
        account: None,
        me: Some("U_alex".into()),
        story: key(story),
        repo: "shop/pay".into(),
        branch: format!("feat/{story}"),
        agent: Some("claude".into()),
        phase,
        step: None,
        hold: None,
        wait: None,
        since: at(since),
        round: 0,
        pr: None,
        spent: Spent::default(),
        place: None,
        trouble: None,
        last_run: None,
        has_begun: phase != Phase::Queued,
        left: None,
    }
}
