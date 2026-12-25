//! Boards without sprints: both kinds, with a backlog and without one.

use super::*;
use crate::domain::{BoardKind, Limits, ON_BOARD};
use crate::jira::fake::data::Issue;
use crate::ports::Part;

const FEATURES: &str = "/rest/agile/1.0/board/7/features";

fn names(data: &JiraData) -> Vec<&str> {
    data.columns.iter().map(|x| x.name.as_str()).collect()
}

fn asks(reader: &Reader, part: &str) -> bool {
    let seen = reader.fake.seen();
    seen.iter().any(|x| x.url.path().ends_with(part))
}

/// Jira names a column for the backlog although it is off.
#[tokio::test(start_paused = true)]
async fn a_company_managed_board_without_a_backlog_has_only_its_columns() {
    let (reader, read) = Reader::with(Data::kanban()).await;

    assert_eq!(read.board, BoardKind::Columns);
    assert_eq!(names(&read), ["To Do", "In Progress", "Done"]);
    assert_eq!(order(&read, None), ["PAY-1", "PAY-2", "PAY-3", "PAY-4"]);
    assert!(!asks(&reader, "/backlog"));
    assert!(!asks(&reader, "/features"), "it has none");
}

#[tokio::test(start_paused = true)]
async fn the_backlog_of_a_company_managed_board_is_its_first_column() {
    let (reader, read) = Reader::with(Data::kanban_with_backlog()).await;

    assert_eq!(read.board, BoardKind::BacklogColumn);
    assert_eq!(names(&read), ["Backlog", "To Do", "In Progress", "Done"]);
    assert_eq!(order(&read, None), ["PAY-1", "PAY-2", "PAY-3", "PAY-4"]);
    assert!(!asks(&reader, "/sprint"));
    assert_eq!(reader.next().await.data, None);
}

/// Then nothing stands for the backlog, and all columns are on the board.
#[tokio::test(start_paused = true)]
async fn a_first_column_with_a_status_is_no_proof_of_a_backlog() {
    let mut data = Data::kanban();
    data.columns.as_array_mut().expect("columns").remove(0);
    let path = format!("{LISTS}/backlog");
    let text = "Backlogs are not supported on this board";
    data.broken.insert(path, Reply::error(400, text));

    let (_reader, read) = Reader::with(data).await;

    assert_eq!(read.board, BoardKind::Columns);
    assert_eq!(names(&read), ["To Do", "In Progress", "Done"]);
}

#[tokio::test(start_paused = true)]
async fn a_backlog_that_jira_does_not_tell_about_stays_unclear_until_it_does() {
    let path = format!("{LISTS}/backlog");
    let mut data = Data::kanban_with_backlog();
    data.once(&path, trouble());
    let reader = Reader::new(data);

    let first = reader.jira.fetch(&Ask::everything()).await;
    let first = first.expect("should read").data.expect("data");
    let second = reader.next().await.data.expect("news");
    reader.break_list("backlog", trouble());
    let third = reader.next().await;

    assert_eq!(first.board, BoardKind::Unclear);
    assert_eq!(second.board, BoardKind::BacklogColumn);
    let third = third.data.map_or(second.board, |data| data.board);
    assert_eq!(third, BoardKind::BacklogColumn, "it was told before");
}

/// Jira's list of the board has the stories of the backlog too.
#[tokio::test(start_paused = true)]
async fn the_backlog_of_a_team_managed_board_is_a_list_of_its_own() {
    let (reader, read) = Reader::with(Data::team_kanban()).await;

    assert_eq!(read.board, BoardKind::ColumnsAndBacklog);
    assert_eq!(order(&read, Some(ON_BOARD)), ["PAY-1", "PAY-2"]);
    assert_eq!(order(&read, None), ["PAY-3", "PAY-4"]);
    assert_eq!(names(&read), ["To Do", "In Progress", "Done"]);

    reader.fake.edit(|data| {
        let now = data.clock.now();
        let go = |issue: &mut Issue, to| (issue.sprint, issue.updated) = (to, now);
        go(data.issue(3), Some(ON_BOARD));
        go(data.issue(1), None);
    });
    reader.next().await;
    let read = reader.jira.fetch(&Ask::everything()).await;
    let read = read.expect("should read").data.expect("data");

    assert_eq!(order(&read, Some(ON_BOARD)), ["PAY-2", "PAY-3"]);
    assert_eq!(order(&read, None), ["PAY-1", "PAY-4"]);
}

/// The two lists share stories, which is no reason to ask again.
#[tokio::test(start_paused = true)]
async fn a_shared_story_is_no_doubt() {
    let (reader, _) = Reader::with(Data::team_kanban()).await;

    let requests = reader.requests_of_next().await;

    assert!(!requests.iter().any(is_for_ids));
}

/// Otherwise the stories of the backlog would show up on the board.
#[tokio::test(start_paused = true)]
async fn a_backlog_that_can_not_be_read_keeps_its_stories() {
    let (reader, before) = Reader::with(Data::team_kanban()).await;
    for (list, missing) in [("backlog", None), ("issue", Some(ON_BOARD))] {
        reader.fake.edit(|data| data.broken.clear());
        reader.next().await;
        reader.break_list(list, trouble());

        let fetched = reader.next().await;

        assert_eq!(fetched.missing, [Part::Stories(missing)], "{list}");
        let data = fetched.data.expect("news");
        for list in [None, Some(ON_BOARD)] {
            assert_eq!(order(&data, list), order(&before, list));
        }
    }
}

#[tokio::test(start_paused = true)]
async fn a_backlog_can_be_turned_on() {
    let mut data = Data::team_kanban();
    data.features.clear();
    let (reader, read) = Reader::with(data).await;
    assert_eq!(read.board, BoardKind::Columns);
    assert_eq!(order(&read, None).len(), 4);

    reader.fake.edit(|data| data.features.push("BACKLOG"));
    advance(Duration::from_secs(60 * 60)).await;
    let read = reader.next().await.data.expect("news");

    assert_eq!(read.board, BoardKind::ColumnsAndBacklog);
    assert_eq!(order(&read, Some(ON_BOARD)), ["PAY-1", "PAY-2"]);
    assert_eq!(order(&read, None), ["PAY-3", "PAY-4"]);
}

/// As long as Jira does not tell, there may be a backlog.
#[tokio::test(start_paused = true)]
async fn without_its_features_a_team_managed_board_is_unclear() {
    let mut data = Data::team_kanban();
    data.broken.insert(FEATURES.into(), trouble());

    let (_reader, read) = Reader::with(data).await;

    assert_eq!(read.board, BoardKind::Unclear);
    assert_eq!(order(&read, None).len(), 4);
}

#[tokio::test(start_paused = true)]
async fn columns_have_the_limits_of_the_board() {
    let limits = |least, most, skips_sub_tasks| Limits {
        least,
        most,
        skips_sub_tasks,
    };
    for (constraint, expected) in [
        ("issueCount", limits(Some(1), Some(3), false)),
        ("issueCountExclSubs", limits(Some(1), Some(3), true)),
        ("none", Limits::default()),
    ] {
        for mut data in [Data::scrum(), Data::team_kanban()] {
            data.constraint = constraint;
            data.columns[1]["min"] = json!(1);
            data.columns[1]["max"] = json!(3);

            let (_reader, read) = Reader::with(data).await;

            assert_eq!(read.columns[1].limits, expected, "{constraint}");
            let none = read.columns[0].limits;
            assert_eq!((none.least, none.most), (None, None));
        }
    }
}

/// A limit that we don't understand must not look like one.
#[tokio::test(start_paused = true)]
async fn odd_limits_are_none() {
    for odd in [json!(null), json!("3"), json!(-1), json!(1.5), json!({})] {
        let mut data = Data::kanban();
        data.constraint = "issueCount";
        data.columns[1]["max"] = odd.clone();

        let (_reader, read) = Reader::with(data).await;

        assert_eq!(read.columns[0].limits.most, None, "{odd}");
    }
}

/// Until the backlog was read once, all of its stories seem to be on the board.
#[tokio::test(start_paused = true)]
async fn a_board_whose_backlog_was_never_read_is_not_told() {
    let mut data = Data::team_kanban();
    data.broken.insert(format!("{LISTS}/backlog"), trouble());
    let reader = Reader::new(data);

    let first = reader.jira.fetch(&Ask::everything()).await;

    let missing = first.expect("should read").missing;
    let lists = [None, Some(ON_BOARD)].map(Part::Stories);
    assert_eq!(missing, lists);
}

/// Only a company-managed board names a column for a backlog that it lacks.
#[tokio::test(start_paused = true)]
async fn a_team_managed_board_keeps_an_empty_first_column() {
    let mut data = Data::team_kanban();
    let columns = data.columns.as_array_mut().expect("columns");
    columns.insert(0, json!({"name": "Ideas", "statuses": []}));

    let (_reader, read) = Reader::with(data).await;

    assert_eq!(names(&read), ["Ideas", "To Do", "In Progress", "Done"]);
}

/// Like Jira's backlog. It would be the only card that can't go there.
#[tokio::test(start_paused = true)]
async fn an_epic_is_no_card_beside_a_backlog() {
    let mut data = Data::team_kanban();
    let epic = json!({"name": "Epic", "subtask": false, "hierarchyLevel": 1});
    data.set(1, "issuetype", epic);

    let (_reader, read) = Reader::with(data).await;

    assert_eq!(order(&read, Some(ON_BOARD)), ["PAY-2"]);
}
