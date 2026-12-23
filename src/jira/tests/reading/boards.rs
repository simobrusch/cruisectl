//! Boards of all kinds, and odd stories on them.

use super::*;
use crate::domain::{BoardKind, StatusId, StoryKey};
use crate::jira::{BoardChoice, boards};

fn simple(features: &[&'static str]) -> Data {
    Data {
        kind: "simple",
        features: features.to_vec(),
        ..Data::scrum()
    }
}

#[tokio::test(start_paused = true)]
async fn a_scrum_board_is_read() {
    let mut data = Data::scrum();
    let alex = json!({"accountId": "alex-1", "displayName": "Al\u{1b}ex"});
    data.set(1, "assignee", alex);
    data.set(1, "summary", json!("Pay by\u{202e} card\n"));
    data.set(1, "status", status("3", "Review"));

    let (_reader, read) = Reader::with(data).await;

    assert_eq!(read.me.name, "Alex");
    assert_eq!(order(&read, Some(1)), ["PAY-1", "PAY-2"]);
    assert_eq!(order(&read, Some(2)), ["PAY-3"]);
    assert_eq!(order(&read, None), ["PAY-4"]);
    let story = find(&read, "10001");
    assert_eq!(story.title, "Pay by card");
    assert_eq!((&*story.kind, &*story.status.name), ("Story", "Review"));
    assert_eq!(
        story.assignee.as_ref().map(|x| &x.name),
        Some(&read.me.name)
    );
    let columns: Vec<_> = read.columns.iter().map(|x| x.statuses.len()).collect();
    assert_eq!(columns, [1, 2, 1]);
    assert_eq!(read.columns[1].statuses[1], StatusId("3".into()));
    let sprint = &read.sprints[0];
    assert_eq!((&*sprint.name, &*sprint.goal), ("Sprint 1", "Cards"));
    // In New York it's still December.
    assert_eq!(sprint.ends, Some(jiff::civil::date(2027, 1, 1)));
    assert_eq!(read.sprints[1].ends, None);
}

#[tokio::test(start_paused = true)]
async fn a_kanban_board_has_no_sprints() {
    for features in [vec![], vec!["BACKLOG"]] {
        let has_backlog = !features.is_empty();
        let data = Data {
            features,
            ..Data::kanban()
        };

        let (reader, read) = Reader::with(data).await;

        assert!(read.sprints.is_empty());
        assert_eq!(order(&read, None), ["PAY-1", "PAY-2", "PAY-3", "PAY-4"]);
        let seen = reader.fake.seen();
        let asked = |part: &str| seen.iter().any(|x| x.url.path().ends_with(part));
        assert!(!asked("/sprint"));
        assert_eq!(asked("/backlog"), has_backlog);
        assert_eq!(reader.next().await.data, None);
    }
}

#[tokio::test(start_paused = true)]
async fn it_says_where_the_stories_are() {
    use BoardKind::{Columns, ColumnsAndBacklog, Sprints};
    let kanban = |features: &[&'static str]| Data {
        features: features.to_vec(),
        ..Data::kanban()
    };
    let between_sprints = Data {
        sprints: Vec::new(),
        ..Data::scrum()
    };
    let team = |features: &[&'static str]| Data {
        kind: "simple",
        ..kanban(features)
    };
    for (data, expected) in [
        (Data::scrum(), Sprints),
        (between_sprints, Sprints),
        (simple(&["SPRINTS", "BACKLOG"]), Sprints),
        (kanban(&[]), Columns),
        (kanban(&["BACKLOG"]), ColumnsAndBacklog),
        (team(&[]), Columns),
        (team(&["BACKLOG"]), ColumnsAndBacklog),
    ] {
        let name = format!("{} {:?}", data.kind, data.features);
        let (_reader, read) = Reader::with(data).await;
        assert_eq!(read.board, expected, "{name}");
    }
    // As long as Jira does not tell, there may be a backlog.
    let mut data = kanban(&[]);
    let path = "/rest/agile/1.0/board/7/features";
    data.broken.insert(path.into(), trouble());
    let (_reader, read) = Reader::with(data).await;
    assert_eq!(read.board, ColumnsAndBacklog);
}

/// Jira's documentation has other names than its answers.
#[tokio::test(start_paused = true)]
async fn features_have_two_kinds_of_names() {
    use BoardKind::{Columns, ColumnsAndBacklog, Sprints};
    let on = |field: &str, name: &str| json!({field: name, "state": "ENABLED"});
    let off = |field: &str, name: &str| json!({field: name, "state": "DISABLED"});
    for (features, expected) in [
        (json!([on("feature", "jsw.agility.sprints")]), Sprints),
        (json!([on("boardFeature", "SPRINTS")]), Sprints),
        (json!([off("feature", "jsw.agility.sprints")]), Columns),
        (json!([off("boardFeature", "SPRINTS")]), Columns),
        (
            json!([
                off("feature", "jsw.agility.sprints"),
                on("feature", "jsw.agility.backlog")
            ]),
            ColumnsAndBacklog,
        ),
        // Without a name that we know, sprints are likely.
        (json!([on("feature", "jsw.new.sprints")]), Sprints),
        (json!([]), Sprints),
    ] {
        let mut data = simple(&["SPRINTS"]);
        let path = "/rest/agile/1.0/board/7/features";
        let reply = Reply::json(200, &json!({ "features": features }));
        data.broken.insert(path.into(), reply);

        let (_reader, read) = Reader::with(data).await;

        assert_eq!(read.board, expected, "{features}");
    }
}

/// Then only the refusal of the sprints tells that there are none.
#[tokio::test(start_paused = true)]
async fn a_board_with_unknown_features_is_read() {
    let mut data = Data::kanban();
    data.kind = "simple";
    let path = "/rest/agile/1.0/board/7/features";
    data.broken.insert(path.into(), trouble());

    let (reader, read) = Reader::with(data).await;

    assert!(read.sprints.is_empty());
    assert_eq!(read.stories.len(), 4);
    assert_eq!(reader.next().await.problems, Vec::<String>::new());
}

#[tokio::test(start_paused = true)]
async fn a_team_managed_board_without_estimates_shows_none() {
    for (features, points) in [
        (vec!["SPRINTS", "BACKLOG"], None),
        (vec!["SPRINTS", "BACKLOG", "ESTIMATION"], Some(3.0)),
    ] {
        let mut data = simple(&features);
        data.set(1, "customfield_10016", json!(3));

        let (_reader, read) = Reader::with(data).await;

        assert_eq!(read.sprints.len(), 2);
        assert_eq!(find(&read, "10001").points, points);
    }
}

#[tokio::test(start_paused = true)]
async fn estimates_come_from_the_field_of_the_board() {
    let mut data = Data::scrum();
    data.set(1, "customfield_10016", json!(2.5));
    data.set(1, "customfield_10099", json!(8));
    let (reader, read) = Reader::with(data).await;
    assert_eq!(find(&read, "10001").points, Some(2.5));

    // The story itself does not change with the board.
    reader.fake.edit(|data| {
        data.estimation["field"]["fieldId"] = json!("customfield_10099");
    });
    let mut last = None;
    for _ in 0..31 {
        advance(Duration::from_secs(100)).await;
        last = reader.next().await.data.or(last);
    }
    assert_eq!(find(&last.expect("data"), "10001").points, Some(8.0));

    for odd in ["timeoriginalestimate", "customfield_1,comment", ""] {
        let mut data = Data::scrum();
        data.estimation["field"]["fieldId"] = json!(odd);
        let (reader, read) = Reader::with(data).await;
        assert_eq!(find(&read, "10001").points, None);
        let seen = reader.fake.seen();
        let lists = seen.iter().filter(|x| !is_for_ids(x));
        let mut fields = lists.flat_map(|x| param(x, "fields"));
        assert!(fields.all(|x| x == "summary,issuetype,status,assignee,parent"));
    }
}

#[tokio::test(start_paused = true)]
async fn several_active_sprints_are_kept() {
    let mut data = Data::scrum();
    data.sprints[1]["state"] = json!("active");

    let (_reader, read) = Reader::with(data).await;

    let active: Vec<_> = read.sprints.iter().map(|x| (x.id, x.active)).collect();
    assert_eq!(active, [(1, true), (2, true)]);
    assert_eq!(order(&read, Some(2)), ["PAY-3"]);
}

#[tokio::test(start_paused = true)]
async fn an_unknown_field_type_does_not_lose_the_story() {
    for odd in [
        json!(null),
        json!(7),
        json!("x"),
        json!([1]),
        json!({"a": {}}),
    ] {
        let mut data = Data::scrum();
        for field in ["issuetype", "status", "assignee", "parent", "summary"] {
            data.set(1, field, odd.clone());
        }
        data.set(1, "customfield_10016", odd.clone());

        let (_reader, read) = Reader::with(data).await;

        let story = find(&read, "10001");
        assert_eq!(story.key.0, "PAY-1", "{odd}");
        assert_eq!(story.kind, "Unknown");
        assert_eq!(story.status.name, "Unknown");
        assert_eq!(story.epic, None);
        assert!(!story.title.is_empty());
    }
}

#[tokio::test(start_paused = true)]
async fn only_an_epic_is_shown_as_one() {
    let mut data = Data::scrum();
    let parent = |level: Value| {
        let kind = json!({ "hierarchyLevel": level });
        json!({"key": "PAY-90", "fields": {"issuetype": kind}})
    };
    data.set(1, "parent", parent(json!(1)));
    data.set(2, "parent", parent(json!(0)));
    data.set(3, "parent", parent(json!(null)));
    data.set(4, "parent", json!({"key": "PAY-90"}));
    let sub_task = json!({"name": "Sub-task", "subtask": true});
    data.set(4, "issuetype", sub_task);

    let (_reader, read) = Reader::with(data).await;

    let epic = Some(StoryKey("PAY-90".into()));
    let epics: Vec<_> = read.stories.iter().map(|x| x.epic.clone()).collect();
    assert_eq!(epics, [epic.clone(), None, epic, None]);
    let parents: Vec<_> = read.stories.iter().map(|x| x.sub_task_of.clone()).collect();
    let parent = Some(StoryKey("PAY-90".into()));
    assert_eq!(parents, [None, parent.clone(), None, parent]);
}

#[tokio::test(start_paused = true)]
async fn without_permission_the_user_learns_why_it_is_empty() {
    let mut data = Data::scrum();
    data.can_see = false;
    data.issues.clear();

    let fetched = Reader::new(data).jira.fetch(&Ask::everything()).await;

    let text = "Your account can't see the stories of PAY in Jira. \
                Ask an administrator for access.";
    assert_eq!(fetched.expect("should read").problems, [text]);
}

#[tokio::test(start_paused = true)]
async fn all_boards_of_a_project_can_be_picked() {
    let fake = Fake::start();
    let kinds = ["scrum", "kanban", "simple", "simple"];
    let names = [
        json!("Pay\u{7}ments"),
        json!("Support"),
        json!(null),
        json!("Web"),
    ];
    for (at, (kind, name)) in kinds.iter().zip(names).enumerate() {
        let board = json!({"id": at + 1, "name": name, "type": kind});
        let page = json!({"isLast": at == 3, "values": [board]});
        fake.on(
            "GET",
            SITE,
            "/rest/agile/1.0/board",
            Reply::json(200, &page),
        );
    }
    for (id, state) in [(3, "ENABLED"), (4, "DISABLED")] {
        let features = json!({"features": [{"boardFeature": "SPRINTS", "state": state}]});
        let path = format!("/rest/agile/1.0/board/{id}/features");
        fake.on("GET", SITE, &path, Reply::json(200, &features));
    }

    let found = boards(&client(&fake), "PAY").await;

    let choice = |id, name: &str, has_sprints| BoardChoice {
        id,
        name: name.into(),
        has_sprints,
    };
    let expected = vec![
        choice(1, "Payments", true),
        choice(2, "Support", false),
        choice(3, "Board 3", true),
        choice(4, "Web", false),
    ];
    assert_eq!(found, Ok(expected));
    let first = &fake.seen()[0];
    assert_eq!(param(first, "projectKeyOrId"), ["PAY"]);
}

/// Jira's backlog has them in a panel of their own.
#[tokio::test(start_paused = true)]
async fn epics_are_not_listed_among_the_stories() {
    let epic = json!({"name": "Epic", "subtask": false, "hierarchyLevel": 1});
    for mut data in [simple(&["SPRINTS", "BACKLOG"]), Data::scrum()] {
        for (number, sprint) in [(5, None), (6, None), (7, Some(1))] {
            data.add(number, sprint);
        }
        data.set(5, "issuetype", epic.clone());
        data.set(7, "issuetype", epic.clone());

        let (reader, read) = Reader::with(data).await;

        assert_eq!(order(&read, None), ["PAY-4", "PAY-6"]);
        assert_eq!(order(&read, Some(1)), ["PAY-1", "PAY-2"]);
        let ranks: Vec<_> = read.stories.iter().map(|x| x.rank).collect();
        assert_eq!(ranks, [0, 1, 2, 3, 4]);

        // A story can become an epic, and the other way round.
        let story = json!({"name": "Story", "subtask": false, "hierarchyLevel": 0});
        reader.fake.edit(|data| {
            data.set(5, "issuetype", story);
            data.set(6, "issuetype", epic.clone());
        });
        let read = reader.next().await.data.expect("news");
        assert_eq!(order(&read, None), ["PAY-4", "PAY-5"]);
    }
}

/// A board without sprints can show epics as cards.
#[tokio::test(start_paused = true)]
async fn epics_stay_on_a_board_without_sprints() {
    let mut data = Data::kanban();
    let epic = json!({"name": "Epic", "subtask": false, "hierarchyLevel": 1});
    data.set(2, "issuetype", epic);

    let (_reader, read) = Reader::with(data).await;

    assert!(
        order(&read, None).contains(&"PAY-2".to_string()),
        "{read:?}"
    );
}
