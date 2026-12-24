//! Tests of the sprints of the demo, which start and end like real ones.

use jiff::SignedDuration;

use super::{jira, key, now};
use crate::demo::ports;
use crate::domain::{IssueId, SprintContents, SprintState};
use crate::ports::{NewSprint, Ports, SprintStart};

async fn contents(ports: &Ports, id: u64) -> SprintContents {
    let contents = ports.jira.sprint_contents(id).await;
    contents.expect("a sprint")
}

async fn names(ports: &Ports) -> Vec<(String, bool)> {
    let sprints = jira(ports).await.sprints.into_iter();
    sprints.map(|sprint| (sprint.name, sprint.active)).collect()
}

#[tokio::test]
async fn the_sprint_has_a_story_that_the_board_does_not_show() {
    let ports = ports(now());
    let hidden = |contents: SprintContents| {
        let items = contents.items.into_iter();
        let hidden = items.filter(|item| !item.is_on_board);
        hidden.map(|item| item.key).collect::<Vec<_>>()
    };
    assert_eq!(hidden(contents(&ports, 42).await), [key("WEB-12")]);

    let gone = [IssueId("20012".into()), IssueId("nobody".into())];
    let refused = ports.jira.drop_from_sprint(42, &gone).await;

    assert_eq!(refused, Ok(vec![gone[1].clone()]));
    assert_eq!(hidden(contents(&ports, 42).await), []);
}

#[tokio::test]
async fn a_new_sprint_starts_and_the_old_one_ends_for_good() {
    let ports = ports(now());
    let new = NewSprint {
        name: "Sprint 44".into(),
        goal: String::new(),
    };
    ports.jira.create_sprint(&new).await.expect("created");
    let next = ports.jira.sprint(43).await.expect("a sprint");
    let start = SprintStart {
        expected: next,
        goal: "Refunds".into(),
        starts: now(),
        ends: now() + SignedDuration::from_hours(14 * 24),
    };
    ports.jira.start_sprint(&start).await.expect("started");
    // It isn't as expected any more.
    assert!(ports.jira.start_sprint(&start).await.is_err());
    let old = contents(&ports, 42).await.sprint;
    ports.jira.close_sprint(&old).await.expect("closed");
    assert!(ports.jira.close_sprint(&old).await.is_err());

    let name = |id: u64, active| (format!("Sprint {id}"), active);
    assert_eq!(names(&ports).await, [name(43, true), name(44, false)]);
    let closed = contents(&ports, 42).await.sprint;
    assert_eq!(closed.state, SprintState::Closed);
}
