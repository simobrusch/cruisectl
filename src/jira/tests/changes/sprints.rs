//! Stories that go into a sprint or into the backlog.

use std::time::Duration;

use super::*;

pub(super) const SPRINT_2: &str = "/rest/agile/1.0/sprint/2/issue";
const TO_BACKLOG: &str = "/rest/agile/1.0/backlog/7/issue";

/// Stories from PAY-5 on in the backlog.
pub(super) async fn with_backlog(count: u64) -> Reader {
    let mut data = Data::scrum();
    for number in 5..5 + count {
        data.add(number, None);
    }
    Reader::once(data).await.0
}

#[tokio::test(start_paused = true)]
async fn stories_go_to_the_end_in_the_given_order() {
    let reader = with_backlog(2).await;
    let start = reader.fake.seen().len();

    let refused = reader
        .jira
        .set_sprint(&to_sprint([6, 5], None, Some(2)))
        .await;

    assert_eq!(refused, Ok(vec![]));
    assert_eq!(reader.really(Some(2)), ["PAY-3", "PAY-6", "PAY-5"]);
    let body = json!({
        "issues": ["10006", "10005"], "rankAfterIssue": "PAY-3", "rankCustomFieldId": 10_019,
    });
    assert_eq!(reader.changes(), [body]);
    assert_eq!(reader.requests_since(start).len(), 3);

    let back = reader.jira.set_sprint(&to_sprint([6], Some(2), None)).await;

    assert_eq!(back, Ok(vec![]));
    assert_eq!(reader.really(None), ["PAY-4", "PAY-6"]);
}

/// Jira can put a story only behind another one.
#[tokio::test(start_paused = true)]
async fn in_an_empty_sprint_the_first_story_goes_ahead() {
    let reader = with_backlog(2).await;
    reader.fake.edit(|data| data.remove(3));

    let refused = reader
        .jira
        .set_sprint(&to_sprint([6, 4, 5], None, Some(2)))
        .await;

    assert_eq!(refused, Ok(vec![]));
    assert_eq!(reader.really(Some(2)), ["PAY-6", "PAY-4", "PAY-5"]);
    assert_eq!(reader.changes().len(), 2);
}

#[tokio::test(start_paused = true)]
async fn a_colleagues_change_is_never_overwritten() {
    let mut data = Data::scrum();
    data.sprints
        .push(json!({"id": 3, "name": "Sprint 3", "state": "future"}));
    for number in 5..=8 {
        data.add(number, None);
    }
    let (reader, _) = Reader::once(data).await;
    reader.fake.edit(|data| {
        data.issue(4).sprint = Some(1);
        data.issue(5).sprint = Some(2);
        data.issue(6).sprint = Some(3);
        data.issue(8).sprint = Some(99);
    });

    let refused = reader
        .jira
        .set_sprint(&to_sprint(4..=7, None, Some(2)))
        .await;

    let from = "Someone else moved it from the backlog to";
    assert_eq!(
        refused,
        Ok(vec![
            refusal(4, &format!("{from} Sprint 1.")),
            refusal(5, &format!("{from} Sprint 2.")),
            refusal(6, &format!("{from} Sprint 3.")),
        ])
    );
    assert_eq!(reader.changes()[0]["issues"], json!(["10007"]));
    assert_eq!(reader.really(Some(1)), ["PAY-1", "PAY-2", "PAY-4"]);
}

/// Jira's backlog doesn't list stories that are done.
#[tokio::test(start_paused = true)]
async fn a_story_that_its_list_leaves_out_is_where_jira_says() {
    let (reader, _) = Reader::once(Data::scrum()).await;
    let done = json!({"id": "4", "name": "Done"});
    reader.fake.edit(|data| data.set(4, "status", done));

    let planned = reader.jira.set_sprint(&to_sprint([4], None, Some(1))).await;

    assert_eq!(planned, Ok(vec![]));
    assert_eq!(reader.really(Some(1)), ["PAY-1", "PAY-2", "PAY-4"]);
}

/// Looking for each of them would take too many requests.
#[tokio::test(start_paused = true)]
async fn of_many_stories_that_are_gone_only_some_are_looked_for() {
    let mut data = Data::scrum();
    data.sprints
        .push(json!({"id": 3, "name": "Sprint 3", "state": "future"}));
    for number in 5..30 {
        data.add(number, Some(3));
    }
    let (reader, _) = Reader::once(data).await;
    let start = reader.fake.seen().len();

    let refused = reader
        .jira
        .set_sprint(&to_sprint(5..30, None, Some(2)))
        .await;

    let refused = refused.expect("should answer");
    assert_eq!(refused.len(), 25);
    assert!(refused[0].why.ends_with("to Sprint 3."), "{refused:?}");
    assert!(
        refused[24].why == "Jira's list of the backlog doesn't show it any more.",
        "{refused:?}"
    );
    assert_eq!(reader.requests_since(start).len(), 2 + 20);
}

#[tokio::test(start_paused = true)]
async fn a_single_story_has_a_plain_error() {
    let reader = with_backlog(1).await;
    reader.fake.edit(|data| {
        data.once(SPRINT_2, Reply::error(429, "Slow down."));
        data.once(TO_BACKLOG, Reply::error(403, "Not you."));
    });

    let busy = reader.jira.set_sprint(&to_sprint([5], None, Some(2))).await;
    tokio::time::advance(Duration::from_secs(60)).await;
    let denied = reader.jira.set_sprint(&to_sprint([1], Some(1), None)).await;

    let busy = busy.expect_err("should be busy").error;
    assert!(matches!(busy, PortError::Busy { .. }), "{busy:?}");
    assert_eq!(denied, Ok(vec![refusal(1, "Not you.")]));
}

#[tokio::test(start_paused = true)]
async fn a_board_without_sprints_says_so() {
    for kind in ["kanban", "simple"] {
        let data = Data {
            kind,
            ..Data::kanban()
        };
        let (reader, _) = Reader::once(data).await;
        let start = reader.fake.seen().len();

        for to in [Some(1), None] {
            let result = reader.jira.set_sprint(&to_sprint([1], None, to)).await;

            let text = "This board has no sprints, so stories can't be planned here.";
            assert_eq!(result, Err(PortError::Refused(text.into()).into()));
        }
        assert_eq!(reader.requests_since(start), Vec::<String>::new());
    }
}

#[tokio::test(start_paused = true)]
async fn a_team_managed_board_with_sprints_works_without_a_fetch() {
    let data = Data {
        kind: "simple",
        features: vec!["SPRINTS", "BACKLOG"],
        ..Data::scrum()
    };
    let reader = Reader::new(data);

    let refused = reader.jira.set_sprint(&to_sprint([4], None, Some(1))).await;

    assert_eq!(refused, Ok(vec![]));
    assert_eq!(reader.really(Some(1)), ["PAY-1", "PAY-2", "PAY-4"]);
}

#[tokio::test(start_paused = true)]
async fn a_sub_task_follows_its_story() {
    let mut data = Data::scrum();
    data.issue(2).fields["issuetype"] = json!({"name": "Sub-task", "subtask": true});
    data.issue(2).fields["parent"] = json!({"key": "PAY-1"});
    let (reader, _) = Reader::once(data).await;

    let refused = reader
        .jira
        .set_sprint(&to_sprint([1, 2], Some(1), Some(2)))
        .await;

    let why = "This is a sub-task and follows its story, so move PAY-1 instead.";
    assert_eq!(refused, Ok(vec![refusal(2, why)]));
    assert_eq!(reader.really(Some(2)), ["PAY-3", "PAY-1"]);
}

#[tokio::test(start_paused = true)]
async fn a_sprint_that_is_gone_is_told() {
    let (reader, _) = Reader::once(Data::scrum()).await;
    reader.fake.edit(|data| {
        data.sprints.remove(1);
        data.issue(3).sprint = None;
    });

    let into_it = reader.jira.set_sprint(&to_sprint([4], None, Some(2))).await;
    let out_of_it = reader
        .jira
        .set_sprint(&to_sprint([3], Some(2), Some(1)))
        .await;

    let into_it = into_it.expect_err("should be gone").error;
    assert!(matches!(into_it, PortError::Refused(_)), "{into_it:?}");
    let why = "Someone else moved it from Sprint 2 to the backlog.";
    assert_eq!(out_of_it, Ok(vec![refusal(3, why)]));
}

#[tokio::test(start_paused = true)]
async fn stories_that_are_there_already_need_no_change() {
    let (reader, _) = Reader::once(Data::scrum()).await;

    let refused = reader
        .jira
        .set_sprint(&to_sprint([1, 2], Some(1), Some(1)))
        .await;

    assert_eq!(refused, Ok(vec![]));
    assert_eq!(reader.changes(), Vec::<Value>::new());
}

#[tokio::test(start_paused = true)]
async fn a_deleted_story_stops_only_itself() {
    let reader = with_backlog(2).await;
    reader.fake.edit(|data| data.remove(5));

    let refused = reader
        .jira
        .set_sprint(&to_sprint([4, 5, 6], None, Some(2)))
        .await;

    assert_eq!(refused, Ok(vec![refusal(5, "Issue does not exist.")]));
    assert_eq!(reader.really(Some(2)), ["PAY-3", "PAY-4", "PAY-6"]);
}

#[tokio::test(start_paused = true)]
async fn sub_tasks_leave_the_look_ups_to_others() {
    let mut data = Data::scrum();
    for number in 5..35 {
        data.add(number, None);
        let fields = &mut data.issue(number).fields;
        fields["issuetype"] = json!({"name": "Sub-task", "subtask": true});
        fields["parent"] = json!({"key": "PAY-1"});
    }
    data.sprints
        .push(json!({"id": 3, "name": "Sprint 3", "state": "future"}));
    data.add(35, Some(3));
    let (reader, _) = Reader::once(data).await;

    let refused = reader
        .jira
        .set_sprint(&to_sprint(5..=35, None, Some(2)))
        .await;

    let why = "Someone else moved it from the backlog to Sprint 3.";
    let refused = refused.expect("should answer");
    assert_eq!(refused.last(), Some(&refusal(35, why)));
}

/// Without its features, only the question for sprints tells.
#[tokio::test(start_paused = true)]
async fn a_board_whose_features_are_unknown_can_be_without_sprints() {
    let reader = Reader::new(Data {
        kind: "simple",
        ..Data::kanban()
    });
    let features = "/rest/agile/1.0/board/7/features";
    reader
        .fake
        .edit(|data| data.once(features, Reply::text(500, "")));

    let result = reader.jira.set_sprint(&to_sprint([1], None, Some(1))).await;

    let text = "This board has no sprints, so stories can't be planned here.";
    assert_eq!(result, Err(PortError::Refused(text.into()).into()));
    assert_eq!(reader.changes(), Vec::<Value>::new());
}

/// Sprint 3 is new since the board was read, and only Jira's answer has its name.
#[tokio::test(start_paused = true)]
async fn a_story_that_moved_names_the_right_one_of_the_sprints_with_one_name() {
    let mut data = Data::scrum();
    for number in 5..=6 {
        data.add(number, None);
    }
    for sprint in &mut data.sprints {
        sprint["name"] = json!("Same");
    }
    let (reader, _) = Reader::once(data).await;
    reader.fake.edit(|data| {
        let new = json!({"id": 3, "name": "Same", "state": "future"});
        data.sprints.push(new);
        data.issue(5).sprint = Some(2);
        data.issue(6).sprint = Some(3);
    });

    let change = to_sprint(5..=6, None, Some(1));
    let refused = reader.jira.set_sprint(&change).await;

    let from = "Someone else moved it from the backlog to";
    assert_eq!(
        refused,
        Ok(vec![
            refusal(5, &format!("{from} Same (ID 2).")),
            refusal(6, &format!("{from} Same (ID 3).")),
        ])
    );
}
