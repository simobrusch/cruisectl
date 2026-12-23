//! Stories that get another place in their list.

use super::*;

/// A backlog with PAY-4 to PAY-7.
fn backlog(mut data: Data) -> Data {
    for number in 5..=7 {
        data.add(number, None);
    }
    data
}

/// PAY-6 before PAY-4.
fn up() -> RankMove {
    to_place(6, Place::Before(key(4)), None, (Some(5), Some(7)))
}

fn make_sub_task(data: &mut Data, number: u64, parent: u64) {
    let fields = &mut data.issue(number).fields;
    fields["issuetype"] = json!({"name": "Sub-task", "subtask": true});
    fields["parent"] = json!({"key": format!("PAY-{parent}")});
}

#[tokio::test(start_paused = true)]
async fn a_story_goes_before_or_after_another_one() {
    let (reader, _) = Reader::once(backlog(Data::scrum())).await;
    let start = reader.fake.seen().len();

    reader.jira.rank(&up()).await.expect("should rank");
    let requests = reader.requests_since(start);
    let down = to_place(4, Place::After(key(7)), None, (Some(6), Some(5)));
    reader.jira.rank(&down).await.expect("should rank");

    let list = "GET /rest/software/1.0/board/7/backlog";
    assert_eq!(requests, [list, "PUT /rest/agile/1.0/issue/rank"]);
    assert_eq!(reader.really(None), ["PAY-6", "PAY-5", "PAY-7", "PAY-4"]);
    let field = 10_019;
    assert_eq!(
        reader.changes(),
        [
            json!({"issues": ["10006"], "rankBeforeIssue": "PAY-4", "rankCustomFieldId": field}),
            json!({"issues": ["10004"], "rankAfterIssue": "PAY-7", "rankCustomFieldId": field}),
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn a_colleagues_change_is_never_overwritten() {
    type Theirs = fn(&mut Data);
    let cases: [(Theirs, &str); 3] = [
        (
            |data| {
                let issue = data.remove(6);
                data.issues.push(issue);
            },
            "the backlog (at the end)",
        ),
        (
            |data| {
                let issue = data.remove(6);
                data.issues.insert(4, issue);
            },
            "the backlog (before PAY-5)",
        ),
        (|data| data.issue(6).sprint = Some(2), "Sprint 2"),
    ];
    for (theirs, place) in cases {
        let (reader, _) = Reader::once(backlog(Data::scrum())).await;
        reader.fake.edit(theirs);

        let ranked = reader.jira.rank(&up()).await;

        let now = place.to_string();
        assert_eq!(ranked, Err(PortError::Changed { now }));
        assert_eq!(reader.changes(), Vec::<Value>::new());
    }
}

/// One of its neighbors moved, not the story.
#[tokio::test(start_paused = true)]
async fn a_neighbor_may_have_moved() {
    let (reader, _) = Reader::once(backlog(Data::scrum())).await;
    reader.fake.edit(|data| data.issue(5).sprint = Some(2));

    reader.jira.rank(&up()).await.expect("should rank");

    assert_eq!(reader.really(None), ["PAY-6", "PAY-4", "PAY-7"]);
}

#[tokio::test(start_paused = true)]
async fn a_story_that_has_its_place_needs_no_change() {
    let (reader, _) = Reader::once(backlog(Data::scrum())).await;

    for place in [
        Place::Before(key(7)),
        Place::After(key(5)),
        Place::After(key(6)),
    ] {
        let change = to_place(6, place, None, (Some(5), Some(7)));
        assert_eq!(reader.jira.rank(&change).await, Ok(()));
    }

    assert_eq!(reader.changes(), Vec::<Value>::new());
}

#[tokio::test(start_paused = true)]
async fn a_neighbor_in_another_list_is_refused() {
    let (reader, _) = Reader::once(backlog(Data::scrum())).await;
    let change = to_place(6, Place::Before(key(1)), None, (Some(5), Some(7)));

    let ranked = reader.jira.rank(&change).await;

    assert_eq!(ranked, refused("PAY-1 is in another list."));
}

#[tokio::test(start_paused = true)]
async fn a_207_with_a_failure_is_a_refusal() {
    let (reader, _) = Reader::once(backlog(Data::scrum())).await;
    reader.fake.edit(|data| data.writes.unranked = vec![6]);

    let ranked = reader.jira.rank(&up()).await;

    assert_eq!(ranked, refused("Jira can't rank this now."));
    assert_eq!(reader.really(None), ["PAY-4", "PAY-5", "PAY-6", "PAY-7"]);
}

#[tokio::test(start_paused = true)]
async fn a_207_is_read_story_by_story() {
    let entry = |id: u64, status: u16| json!({"issueId": id, "status": status});
    let unknown = "Jira's answer doesn't tell what became of every story.";
    for (body, result) in [
        (json!({"entries": [entry(10_006, 200)]}), Ok(())),
        (
            json!({"entries": [entry(10_006, 503)]}),
            refused("Jira refused this (error 503)."),
        ),
        (
            json!({"entries": [entry(10_007, 200)]}),
            Err(PortError::Other(unknown.into())),
        ),
        (json!({}), Err(PortError::Other(unknown.into()))),
    ] {
        let (reader, _) = Reader::once(backlog(Data::scrum())).await;
        reader
            .fake
            .edit(|data| data.once(RANK, Reply::json(207, &body)));

        assert_eq!(reader.jira.rank(&up()).await, result, "{body}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_sub_task_follows_its_story() {
    let mut data = backlog(Data::scrum());
    make_sub_task(&mut data, 6, 5);
    let (reader, _) = Reader::once(data).await;

    let ranked = reader.jira.rank(&up()).await;

    let text = "PAY-6 is a sub-task and follows its story, so rank PAY-5 instead.";
    assert_eq!(ranked, refused(text));
}

/// Jira ranks nothing beside a sub-task, so the story next to it counts.
#[tokio::test(start_paused = true)]
async fn beside_a_sub_task_means_beside_a_story() {
    let mut data = backlog(Data::scrum());
    make_sub_task(&mut data, 5, 4);
    let (reader, _) = Reader::once(data).await;
    let before = to_place(7, Place::Before(key(5)), None, (Some(6), None));

    reader.jira.rank(&before).await.expect("should rank");

    assert_eq!(reader.changes()[0]["rankAfterIssue"], "PAY-4");

    let mut data = backlog(Data::scrum());
    make_sub_task(&mut data, 4, 1);
    let (reader, _) = Reader::once(data).await;
    let first = to_place(7, Place::Before(key(4)), None, (Some(6), None));

    reader.jira.rank(&first).await.expect("should rank");

    assert_eq!(reader.changes()[0]["rankBeforeIssue"], "PAY-5");
}

#[tokio::test(start_paused = true)]
async fn a_board_without_sprints_can_be_ranked() {
    for features in [vec![], vec!["BACKLOG"]] {
        for kind in ["kanban", "simple"] {
            let data = Data {
                kind,
                features: features.clone(),
                ..Data::kanban()
            };
            let (reader, _) = Reader::once(data).await;
            let start = reader.fake.seen().len();
            let change = to_place(4, Place::Before(key(1)), None, (Some(3), None));

            reader.jira.rank(&change).await.expect("should rank");

            assert_eq!(reader.really(None), ["PAY-4", "PAY-1", "PAY-2", "PAY-3"]);
            let requests = reader.requests_since(start);
            assert!(
                !requests.iter().any(|x| x.contains("sprint")),
                "{requests:?}"
            );
        }
    }
}

#[tokio::test(start_paused = true)]
async fn a_list_that_lacks_the_story_for_now_is_no_conflict() {
    let (reader, _) = Reader::once(backlog(Data::scrum())).await;
    let list = "/rest/software/1.0/board/7/backlog";
    reader
        .fake
        .edit(|data| data.once(list, Reply::json(200, &json!({"issues": []}))));

    let ranked = reader.jira.rank(&up()).await;

    let text = "Jira's list of the backlog doesn't show PAY-6, so it can't be ranked.";
    assert_eq!(ranked, refused(text));
}

/// "To the end" names the story that was last.
#[tokio::test(start_paused = true)]
async fn the_end_is_behind_the_story_that_is_last_now() {
    let (reader, _) = Reader::once(backlog(Data::scrum())).await;
    reader.fake.edit(|data| data.issue(7).sprint = Some(2));
    let to_the_end = to_place(4, Place::After(key(7)), None, (None, Some(5)));

    reader.jira.rank(&to_the_end).await.expect("should rank");

    assert_eq!(reader.really(None), ["PAY-5", "PAY-6", "PAY-4"]);
}

/// On such a board, Jira can't tell where the story is.
#[tokio::test(start_paused = true)]
async fn a_story_that_a_board_without_sprints_lacks_is_no_conflict() {
    let (reader, _) = Reader::once(Data::kanban()).await;
    let list = "/rest/software/1.0/board/7/issue";
    reader
        .fake
        .edit(|data| data.once(list, Reply::json(200, &json!({"issues": []}))));
    let change = to_place(4, Place::Before(key(1)), None, (Some(3), None));

    let ranked = reader.jira.rank(&change).await;

    let text = "Jira's list of the board doesn't show PAY-4, so it can't be ranked.";
    assert_eq!(ranked, refused(text));
}

/// The board leaves epics out, so they can't count as neighbors.
#[tokio::test(start_paused = true)]
async fn epics_around_a_story_are_no_change_of_someone_else() {
    let mut data = backlog(Data::scrum());
    let epic = json!({"name": "Epic", "subtask": false, "hierarchyLevel": 1});
    data.issue(5).fields["issuetype"] = epic.clone();
    data.issue(7).fields["issuetype"] = epic;
    let (reader, _) = Reader::once(data).await;

    let up = to_place(6, Place::Before(key(4)), None, (Some(4), None));
    reader.jira.rank(&up).await.expect("should rank");

    assert_eq!(reader.really(None), ["PAY-6", "PAY-4", "PAY-5", "PAY-7"]);
}
