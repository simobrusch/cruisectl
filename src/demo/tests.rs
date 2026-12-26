use jiff::{SignedDuration, Timestamp, civil::date};

use super::ports;
use crate::domain::samples::deeds;
use crate::domain::{
    Deed, ItemRef, SessionState, Snapshot, StoryKey, WorkItem, WorkList, work_list,
};
use crate::ports::{
    Ask, Found, GitHubAsk, GitHubData, JiraData, LoginProblem, PortError, Ports, Sent,
};

mod changes;
mod checks;
mod deeds;
mod details;
mod github;
mod posts;
mod sprints;

fn now() -> Timestamp {
    "2026-03-10T12:00:00Z".parse().expect("valid timestamp")
}

fn key(name: &str) -> StoryKey {
    StoryKey(name.into())
}

async fn jira(ports: &Ports) -> JiraData {
    let fetched = ports
        .jira
        .fetch(&Ask::everything())
        .await
        .expect("demo Jira answers");
    fetched.data.expect("data")
}

async fn github(ports: &Ports) -> GitHubData {
    let fetched = ports.github.fetch(&GitHubAsk::default()).await;
    fetched.expect("demo GitHub answers").data.expect("data")
}

async fn snapshot(ports: &Ports) -> Snapshot {
    let jira = jira(ports).await;
    let github = github(ports).await;
    Snapshot {
        account: None,
        revision: 1,
        demo: true,
        me: jira.me,
        board: jira.board,
        sprints: jira.sprints,
        columns: jira.columns,
        unsaved: Vec::new(),
        edits: Vec::new(),
        posts: Vec::new(),
        elsewhere: 0,
        denied: Vec::new(),
        stories: jira.stories,
        github_me: github.me,
        repos: github.repos,
        prs: github.prs,
        runs: github.runs,
        sessions: ports.agents.sessions().await.expect("demo agents answer"),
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

async fn work(ports: &Ports) -> WorkList {
    work_list(&snapshot(ports).await)
}

fn reasons(items: &[WorkItem]) -> Vec<(String, &str)> {
    let mut reasons: Vec<_> = items
        .iter()
        .map(|w| {
            let item = match &w.item {
                ItemRef::Story(key) => key.to_string(),
                ItemRef::Pr(id) => id.to_string(),
                ItemRef::Work(id) => panic!("a demo has no work {id:?}"),
                ItemRef::Run(id) => format!("run {id}"),
            };
            (item, w.reason.as_str())
        })
        .collect();
    reasons.sort();
    reasons
}

fn expected<'a>(items: &[(&str, &'a str)]) -> Vec<(String, &'a str)> {
    items.iter().map(|(i, r)| (i.to_string(), *r)).collect()
}

/// The keys of one sprint, or of the backlog, in rank order.
async fn ranked(ports: &Ports, sprint: Option<u64>) -> Vec<(String, u32)> {
    let mut stories = jira(ports).await.stories;
    stories.retain(|story| story.sprint == sprint);
    stories.sort_by_key(|story| story.rank);
    stories
        .into_iter()
        .map(|story| (story.key.0, story.rank))
        .collect()
}

fn numbered(keys: &[&str]) -> Vec<(String, u32)> {
    keys.iter().map(ToString::to_string).zip(1..).collect()
}

#[tokio::test]
async fn demo_fills_every_group() {
    let work = work(&ports(now())).await;

    // PR #91 is Lena's PR for PAY-129, so it shows as that story.
    assert_eq!(
        reasons(&work.needs_you),
        expected(&[
            ("PAY-129", "your review"),
            ("PAY-139", "Jonas commented"),
            ("PAY-142", "your check"),
            ("PAY-157", "unclear"),
            ("run 2", "Nightly e2e failed on main"),
            ("run 3", "deployment waits"),
        ])
    );
    assert_eq!(
        reasons(&work.agents_working),
        expected(&[("PAY-148", "copilot works"), ("PAY-151", "claude works")])
    );
    assert_eq!(
        reasons(&work.waiting),
        expected(&[("PAY-133", "waiting for Lena")])
    );
    assert_eq!(reasons(&work.todo), expected(&[("PAY-155", "ready")]));
}

#[tokio::test]
async fn demo_is_the_same_every_time() {
    let first = snapshot(&ports(now())).await;
    let second = snapshot(&ports(now())).await;

    assert_eq!(first, second);
}

/// Every moment in the demo, in a fixed order.
fn moments(s: &Snapshot) -> Vec<Timestamp> {
    let story_comments = s.stories.iter().flat_map(|x| &x.comments);
    let remarks = s.prs.iter().flat_map(|x| &x.remarks);
    let remarks = remarks.flatten().map(|x| x.at);
    let comments = story_comments.map(|x| x.at).chain(remarks);
    let updates = s.prs.iter().map(|x| x.updated);
    let reviews = s.prs.iter().flat_map(|x| &x.reviewers);
    let reviews = reviews.map(|x| x.asked.expect("the demo knows it"));
    let runs = s.runs.iter().map(|x| x.at);
    let sessions = s.sessions.iter().map(|x| x.since);
    comments
        .chain(updates)
        .chain(reviews)
        .chain(runs)
        .chain(sessions)
        .collect()
}

#[tokio::test]
async fn demo_times_follow_the_given_now() {
    let later = now() + SignedDuration::from_hours(48);

    let early = snapshot(&ports(now())).await;
    let late = snapshot(&ports(later)).await;

    assert_eq!(early.sprints[0].ends, Some(date(2026, 3, 14)));
    assert_eq!(late.sprints[0].ends, Some(date(2026, 3, 16)));
    assert_eq!(moments(&early).len(), moments(&late).len());
    for (before, after) in moments(&early).into_iter().zip(moments(&late)) {
        assert_eq!(after.duration_since(before).as_hours(), 48);
        assert!(before < now());
    }
}

#[tokio::test]
async fn demo_has_the_whole_cast() {
    let s = snapshot(&ports(now())).await;

    assert_eq!(s.me.name, "Alex");
    let names: Vec<&str> = s.columns.iter().map(|x| x.name.as_str()).collect();
    assert_eq!(names, ["To Do", "In Progress", "In Review", "Done"]);
    for (index, name) in names.iter().enumerate() {
        let is_there = |story| s.column_of(story) == Some(index);
        assert!(s.stories.iter().any(is_there), "{name}");
    }
    let mut numbers: Vec<u32> = s.prs.iter().map(|pr| pr.id.number).collect();
    numbers.sort_unstable();
    assert_eq!(numbers, [83, 85, 88, 90, 91]);
    assert!(s.prs.iter().all(|pr| pr.id.repo == "shop/billing-api"));
    assert_eq!(s.runs.len(), 8);
    assert!(s.runs.iter().all(|run| !run.known_jobs().is_empty()));
    let sessions: Vec<_> = s
        .sessions
        .iter()
        .map(|x| (x.agent.as_str(), x.story.0.as_str(), x.state.clone()))
        .collect();
    assert_eq!(
        sessions,
        [
            ("claude", "PAY-151", SessionState::Working),
            ("copilot", "PAY-148", SessionState::Working),
            ("claude", "PAY-142", SessionState::Finished),
        ]
    );
}

#[tokio::test]
async fn demo_sprints_hold_the_board_and_the_backlog() {
    let ports = ports(now());
    let data = jira(&ports).await;
    let sprints: Vec<_> = data
        .sprints
        .iter()
        .map(|x| (x.id, x.name.as_str(), x.active))
        .collect();

    assert_eq!(sprints, [(42, "Sprint 42", true), (43, "Sprint 43", false)]);
    assert_eq!(
        ranked(&ports, Some(42)).await,
        numbered(&[
            "PAY-155", "PAY-157", "PAY-158", "PAY-142", "PAY-151", "PAY-148", "PAY-139", "PAY-133",
            "PAY-129", "PAY-130"
        ])
    );
    assert_eq!(
        ranked(&ports, None).await,
        numbered(&["PAY-160", "PAY-161"])
    );
    assert_eq!(
        ranked(&ports, Some(43)).await,
        numbered(&["PAY-163", "PAY-164"])
    );
}

/// Only cruisectl itself pushes.
#[tokio::test]
async fn no_agent_pushes() {
    let sessions = ports(now()).agents.sessions().await;

    for session in sessions.expect("demo agents answer") {
        let output = session.output.to_lowercase();
        assert!(!output.contains("push"), "{output}");
    }
}

/// Nobody may believe that something went to GitHub. The runs are in the demo.
#[tokio::test]
async fn the_demo_does_nothing_else_on_github() {
    let ports = ports(now());
    let hands = ports.hands;
    let data = ports.github.fetch(&GitHubAsk::default()).await;
    let me = data.expect("GitHub").data.and_then(|data| data.me);
    let me = me.expect("a login").id;
    let is_there = |deed: &Deed| {
        matches!(
            deed,
            Deed::Rerun { .. } | Deed::Cancel { .. } | Deed::Start { .. }
        )
    };
    for deed in deeds().into_iter().filter(|deed| !is_there(deed)) {
        let answer = hands.make(&me, &deed).await;
        assert!(matches!(answer, Err(PortError::Refused(_))), "{deed:?}");
        let found = hands.find_out(&me, &deed, &Sent::default()).await;
        assert_eq!(found, Ok(Found::NotMade(None)));

        let answer = hands.make("somebody-else", &deed).await;
        assert!(matches!(answer, Err(PortError::NotSent(_))), "{deed:?}");
        let sent = Sent::default();
        let found = hands.find_out("somebody-else", &deed, &sent).await;
        // Another try wouldn't help, unlike with a deed that wasn't sent.
        let expected = PortError::Login {
            problem: LoginProblem::MissingScope,
            text: "You are logged in to GitHub as somebody else now.".into(),
        };
        assert_eq!(found, Err(expected), "{deed:?}");
    }
}
