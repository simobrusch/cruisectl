//! What keeps stories from being lost from sight when a sprint ends.

use super::sprint_ends::{contents, mixed, sprint, start};
use super::*;
use crate::domain::{Denied, Right, SprintState};
use crate::ports::LoginProblem;

const BACKLOG: &str = "/rest/agile/1.0/backlog/issue";
const PERMISSIONS: &str = "/rest/api/3/mypermissions";

/// Its story has left the sprint, and it went along.
#[tokio::test(start_paused = true)]
async fn a_search_that_lags_behind_leaves_no_sub_task_without_its_story() {
    let mut data = Data::scrum();
    data.add_sub_task(6, 2);
    let (reader, _) = Reader::once(data).await;
    let before = contents(&reader).await;
    assert_eq!(before, ["PAY-1 open", "PAY-2 open", "PAY-6 open of PAY-2"]);
    reader.fake.edit(|data| data.writes.lags = true);
    let moved = reader.jira.set_sprint(&to_sprint([2], Some(1), None)).await;
    assert_eq!(moved, Ok(vec![]));
    reader.fake.edit(|data| data.issue(6).sprint = None);

    assert_eq!(contents(&reader).await, ["PAY-1 open"]);
}

#[tokio::test(start_paused = true)]
async fn an_epic_is_no_story_of_the_board() {
    let mut data = Data::scrum();
    let epic = json!({"name": "Epic", "subtask": false, "hierarchyLevel": 1});
    data.set(2, "issuetype", epic);
    let reader = Reader::new(data);

    let found = contents(&reader).await;

    assert_eq!(found, ["PAY-1 open", "PAY-2 open elsewhere"]);
}

/// Jira takes the names of 50 stories in one search.
#[tokio::test(start_paused = true)]
async fn a_search_that_lags_behind_shows_none_of_many_stories_that_left() {
    let mut data = Data::scrum();
    for number in 100..160 {
        data.add(number, Some(1));
    }
    let (reader, _) = Reader::once(data).await;
    reader.fake.edit(|data| data.writes.lags = true);
    for numbers in [100..150, 150..160] {
        let change = to_sprint(numbers, Some(1), None);
        assert_eq!(reader.jira.set_sprint(&change).await, Ok(vec![]));
    }

    assert_eq!(contents(&reader).await, ["PAY-1 open", "PAY-2 open"]);
}

#[tokio::test(start_paused = true)]
async fn a_search_that_doesnt_end_is_an_error() {
    let mut data = Data {
        page: 1,
        ..Data::scrum()
    };
    for number in 100..130 {
        data.add(number, Some(1));
    }
    let reader = Reader::new(data);

    let found = reader.jira.sprint_contents(1).await;

    assert!(found.is_err(), "{found:?}");
}

#[tokio::test(start_paused = true)]
async fn a_story_that_jira_leaves_out_has_not_left_the_sprint() {
    let reader = Reader::new(mixed());
    let entry = |id: u64, status: u64| json!({"issueId": id, "status": status, "errors": []});
    let answer = json!({"entries": [entry(10_007, 200), entry(10_008, 400)]});
    let reply = Reply::json(207, &answer);
    reader.fake.edit(|data| data.once(BACKLOG, reply));

    let left = reader.jira.drop_from_sprint(1, &[id(7), id(8)]).await;

    assert_eq!(left, Ok(vec![id(8)]));
}

#[tokio::test(start_paused = true)]
async fn a_sprint_with_another_name_isnt_closed() {
    let reader = Reader::new(Data::scrum());
    let before = sprint(&reader, 1).await;
    let rename = |data: &mut Data| data.sprints[0]["name"] = json!("Other");
    reader.fake.edit(rename);

    let closed = reader.jira.close_sprint(&before).await;

    let text = "Somebody changed Sprint 1 in the meantime. Look at it again.";
    assert_eq!(closed, refused(text));
    assert_eq!(sprint(&reader, 1).await.state, SprintState::Active);
}

#[tokio::test(start_paused = true)]
async fn a_refusal_says_which_of_two_sprints_with_one_name_changed() {
    let mut data = Data::scrum();
    data.sprints[1]["name"] = json!("Sprint 1");
    let (reader, _) = Reader::once(data).await;
    let before = sprint(&reader, 1).await;
    let rename = |data: &mut Data| data.sprints[0]["name"] = json!("Other");
    reader.fake.edit(rename);

    let closed = reader.jira.close_sprint(&before).await;

    let text = "Somebody changed Sprint 1 (ID 1) in the meantime. Look at it again.";
    assert_eq!(closed, refused(text));
}

/// Jira keeps whatever isn't sent.
#[tokio::test(start_paused = true)]
async fn only_another_goal_is_sent_and_an_empty_one_too() {
    for (goal, sent) in [("Cards", None), ("", Some("")), ("Cash", Some("Cash"))] {
        let mut data = Data::scrum();
        data.sprints[1]["goal"] = json!("Cards");
        let reader = Reader::new(data);
        let before = sprint(&reader, 2).await;

        assert_eq!(start(&reader, before, goal).await, Ok(()));

        let body = &reader.changes()[0];
        assert_eq!(body.get("goal"), sent.map(|x| json!(x)).as_ref());
    }
}

/// An unknown result would mean that the sprint may have changed.
#[tokio::test(start_paused = true)]
async fn if_the_look_before_a_change_fails_nothing_was_sent() {
    let reader = Reader::new(Data::scrum());
    let before = sprint(&reader, 1).await;
    reader.fake.edit(|data| {
        let trouble = Reply::text(500, "");
        data.broken
            .insert("/rest/agile/1.0/sprint/1".into(), trouble);
    });

    let closed = reader.jira.close_sprint(&before).await;

    assert!(matches!(closed, Err(PortError::NotSent(_))), "{closed:?}");
    assert_eq!(reader.changes(), Vec::<Value>::new());
}

async fn denied(reader: &Reader) -> Result<Vec<Denied>, PortError> {
    let projects = ["PAY", "OPS"].map(String::from);
    reader.jira.denied(&projects).await
}

#[tokio::test(start_paused = true)]
async fn the_rights_are_those_of_each_project() {
    let reader = Reader::new(Data {
        denied_in: vec![("OPS", "EDIT_ISSUES"), ("PAY", "MANAGE_SPRINTS_PERMISSION")],
        ..Data::scrum()
    });

    let may_not = |project: &str, right| Denied {
        project: project.into(),
        right,
    };
    let all = vec![may_not("PAY", Right::Sprints), may_not("OPS", Right::Plan)];
    assert_eq!(denied(&reader).await, Ok(all));
}

/// Only a clear no is one.
#[tokio::test(start_paused = true)]
async fn a_right_that_cant_be_read_is_not_denied() {
    let hidden = Reply::error(404, "No project could be found with key 'PAY'.");
    for reply in [Reply::text(500, ""), hidden] {
        let reader = Reader::new(Data::scrum());
        reader.fake.edit(|data| {
            data.broken.insert(PERMISSIONS.into(), reply);
        });
        assert_eq!(denied(&reader).await, Ok(vec![]));
    }

    let reader = Reader::new(Data::scrum());
    let reply = Reply::text(401, "");
    reader.fake.edit(|data| {
        data.broken.insert(PERMISSIONS.into(), reply);
    });
    let error = denied(&reader).await.expect_err("no login");
    assert_eq!(error, crate::jira::refused(LoginProblem::Rejected));
}
