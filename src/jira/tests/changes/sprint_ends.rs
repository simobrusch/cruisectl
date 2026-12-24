//! Sprints that are read in full, created, started and closed.

use super::*;
use crate::domain::{SprintFacts, SprintItem, SprintState};
use crate::ports::{NewSprint, SprintStart};

const STORIES: &str = "/rest/api/3/issue/bulkfetch";
const START: &str = "2026-12-28T09:00:00Z";
const END: &str = "2027-01-08T11:00:00Z";

/// Such as `OPS-7 open elsewhere`, or `PAY-5 done of PAY-1`.
fn described(item: &SprintItem) -> String {
    let state = if item.is_done { "done" } else { "open" };
    let place = if item.is_on_board { "" } else { " elsewhere" };
    let parent = item.sub_task_of.as_ref();
    let parent = parent.map(|key| format!(" of {key}")).unwrap_or_default();
    format!("{} {state}{place}{parent}", item.key)
}

pub(super) async fn contents(reader: &Reader) -> Vec<String> {
    let contents = reader.jira.sprint_contents(1).await.expect("contents");
    assert_eq!(contents.sprint.name, "Sprint 1");
    contents.items.iter().map(described).collect()
}

/// PAY-1 is done but has an open sub-task, and OPS-7 and OPS-8 are of another board.
pub(super) fn mixed() -> Data {
    let mut data = Data::scrum();
    data.finish(1);
    data.add_sub_task(5, 1);
    data.add_elsewhere(7, Some(1));
    data.add_elsewhere(8, Some(1));
    data.set(
        8,
        "status",
        json!({"id": "77", "name": "Shipped", "statusCategory": {"key": "done"}}),
    );
    data
}

const MIXED: [&str; 5] = [
    "PAY-1 done",
    "PAY-2 open",
    "PAY-5 open of PAY-1",
    "OPS-7 open elsewhere",
    "OPS-8 done elsewhere",
];

fn sorted(mut names: Vec<String>) -> Vec<String> {
    names.sort_unstable();
    names
}

#[tokio::test(start_paused = true)]
async fn a_sprint_is_read_without_the_filter_of_the_board() {
    for page in [100, 1] {
        let reader = Reader::new(Data { page, ..mixed() });

        assert_eq!(
            sorted(contents(&reader).await),
            sorted(MIXED.map(String::from).into())
        );
    }
}

/// There, Jira finds sub-tasks only by their story.
#[tokio::test(start_paused = true)]
async fn hidden_sub_tasks_of_a_team_managed_project_are_found() {
    let mut data = Data {
        kind: "simple",
        features: vec!["SPRINTS", "BACKLOG"],
        ..mixed()
    };
    data.issue(5).key = "OPS-5".into();
    let reader = Reader::new(data);

    let found = contents(&reader).await;

    assert!(
        found.contains(&"OPS-5 open elsewhere of PAY-1".into()),
        "{found:?}"
    );
}

/// Another board can call it done, this one doesn't.
#[tokio::test(start_paused = true)]
async fn only_the_last_column_of_the_board_counts_as_done() {
    let mut data = Data::scrum();
    let done = |id: &str| json!({"id": id, "name": "Done", "statusCategory": {"key": "done"}});
    data.set(1, "status", done("3"));
    data.set(2, "status", done("88"));
    let reader = Reader::new(data);

    assert_eq!(contents(&reader).await, ["PAY-1 open", "PAY-2 open"]);
}

#[tokio::test(start_paused = true)]
async fn a_search_that_lags_behind_hides_nothing_and_shows_nothing_old() {
    let (reader, _) = Reader::once(mixed()).await;
    reader.fake.edit(|data| {
        data.writes.lags = true;
        data.lagging = Some(data.issues.clone());
        // A colleague reopens a story, which the search doesn't know yet.
        data.set(8, "status", json!({"id": "1", "name": "To Do"}));
    });
    let moved = reader.jira.set_sprint(&to_sprint([2], Some(1), None)).await;
    assert_eq!(moved, Ok(vec![]));

    let found = contents(&reader).await;

    assert!(!found.contains(&"PAY-2 open".into()), "{found:?}");
    assert!(found.contains(&"OPS-8 open elsewhere".into()), "{found:?}");
}

/// Otherwise the story would be lost from sight together with the sprint.
#[tokio::test(start_paused = true)]
async fn a_story_that_cant_be_read_is_an_error() {
    let reader = Reader::new(mixed());
    let gone = json!({"issues": [], "issueErrors": [{"id": "10002"}]});
    reader
        .fake
        .edit(|data| data.once(STORIES, Reply::json(200, &gone)));

    let error = reader.jira.sprint_contents(1).await.expect_err("fails");

    assert!(matches!(error, PortError::NotYet(_)), "{error:?}");
}

pub(super) async fn sprint(reader: &Reader, id: u64) -> SprintFacts {
    reader.jira.sprint(id).await.expect("a sprint")
}

#[tokio::test(start_paused = true)]
async fn a_new_sprint_stands_behind_the_others() {
    let reader = Reader::new(Data::scrum());
    let new = NewSprint {
        name: "Sprint 3".into(),
        goal: "Invoices".into(),
    };

    assert_eq!(reader.jira.create_sprint(&new).await, Ok(()));

    let sprints = reader.jira.sprints().await.expect("sprints");
    let names: Vec<_> = sprints.iter().map(|x| (x.name.as_str(), x.state)).collect();
    assert_eq!(
        names,
        [
            ("Sprint 1", SprintState::Active),
            ("Sprint 2", SprintState::Future),
            ("Sprint 3", SprintState::Future),
        ]
    );
    assert_eq!(sprints[2].goal, "Invoices");
}

pub(super) async fn start(
    reader: &Reader,
    expected: SprintFacts,
    goal: &str,
) -> Result<(), PortError> {
    let start = SprintStart {
        expected,
        goal: goal.into(),
        starts: START.parse().expect("a time"),
        ends: END.parse().expect("a time"),
    };
    reader.jira.start_sprint(&start).await
}

#[tokio::test(start_paused = true)]
async fn a_sprint_starts_with_its_dates_and_goal() {
    let reader = Reader::new(Data::scrum());
    let before = sprint(&reader, 2).await;

    assert_eq!(start(&reader, before, "Invoices").await, Ok(()));

    let body = json!({
        "state": "active", "goal": "Invoices",
        "startDate": "2026-12-28T09:00:00.000Z", "endDate": "2027-01-08T11:00:00.000Z",
    });
    assert_eq!(reader.changes(), [body]);
    let now = sprint(&reader, 2).await;
    assert_eq!((now.state, &*now.goal), (SprintState::Active, "Invoices"));
    assert_eq!(now.starts, START.parse().ok());
}

const CHANGED: &str = "Somebody changed Sprint 2 in the meantime. Look at it again.";

#[tokio::test(start_paused = true)]
async fn a_sprint_that_somebody_changed_neither_starts_nor_ends() {
    let changes: [fn(&mut Value); 3] = [
        |sprint| sprint["goal"] = json!("Other"),
        |sprint| sprint["name"] = json!("Other"),
        |sprint| sprint["state"] = json!("active"),
    ];
    for change in changes {
        let reader = Reader::new(Data::scrum());
        let before = sprint(&reader, 2).await;
        reader.fake.edit(|data| change(&mut data.sprints[1]));
        assert_eq!(start(&reader, before, "").await, refused(CHANGED));
        assert_eq!(reader.changes(), Vec::<Value>::new());
    }

    let reader = Reader::new(Data::scrum());
    let before = sprint(&reader, 1).await;
    reader
        .fake
        .edit(|data| data.sprints[0]["state"] = json!("closed"));
    let closed = reader.jira.close_sprint(&before).await;
    assert_eq!(closed, refused(&CHANGED.replace('2', "1")));
    assert_eq!(reader.changes(), Vec::<Value>::new());
}

#[tokio::test(start_paused = true)]
async fn a_closed_sprint_is_closed() {
    let reader = Reader::new(Data::scrum());
    let before = sprint(&reader, 1).await;

    assert_eq!(reader.jira.close_sprint(&before).await, Ok(()));

    assert_eq!(reader.changes(), [json!({"state": "closed"})]);
    assert_eq!(sprint(&reader, 1).await.state, SprintState::Closed);
}

#[tokio::test(start_paused = true)]
async fn a_lost_answer_is_unknown_and_nothing_is_sent_again() {
    for loss in [Loss::BeforeIt, Loss::AfterIt] {
        let reader = Reader::new(Data::scrum());
        let before = sprint(&reader, 1).await;
        reader.fake.edit(|data| data.writes.loss = Some(loss));

        let closed = reader.jira.close_sprint(&before).await;

        assert!(matches!(closed, Err(PortError::NoAnswer(_))), "{closed:?}");
        assert_eq!(reader.changes().len(), 1);
    }
}

#[tokio::test(start_paused = true)]
async fn a_sprint_that_is_gone_is_no_technical_error() {
    let reader = Reader::new(Data::scrum());

    let gone = "Jira doesn't have this sprint any more, or your account can't see it.";
    assert_eq!(reader.jira.sprint(9).await, refused(gone));
}

#[tokio::test(start_paused = true)]
async fn stories_of_other_boards_leave_only_the_sprint_they_were_in() {
    let mut data = mixed();
    data.add_elsewhere(9, Some(2));
    let reader = Reader::new(data);

    let dropped = reader.jira.drop_from_sprint(1, &[id(7), id(9)]).await;

    // Somebody has put OPS-9 into another sprint meanwhile.
    assert_eq!(dropped, Ok(vec![id(9)]));
    assert_eq!(reader.really(Some(2)), ["PAY-3", "OPS-9"]);
    assert_eq!(reader.really(None), ["PAY-4", "OPS-7"]);
}
