//! Stories that go to another status.

use super::*;

const WAYS: &str = "/rest/api/3/issue/10001/transitions";

fn add_way(data: &mut Data, way: Way) {
    data.writes.ways.push(way);
}

#[tokio::test(start_paused = true)]
async fn a_story_moves_along_the_only_way() {
    let (reader, _) = Reader::once(Data::scrum()).await;
    let start = reader.fake.seen().len();

    let now = reader
        .jira
        .move_story(&to_status(1, TO_DO, &IN_PROGRESS))
        .await;

    assert_eq!(now, Ok(named_status("2", "In Progress")));
    assert_eq!(reader.status_of(1), "2");
    assert_eq!(reader.changes(), [json!({"transition": {"id": "21"}})]);
    let requests = [
        format!("GET {WAYS}"),
        format!("GET {STORY}"),
        format!("POST {WAYS}"),
        format!("GET {STORY}"),
    ];
    assert_eq!(reader.requests_since(start), requests);
}

/// Also if it's where we want it: then an undo of ours must not move it.
#[tokio::test(start_paused = true)]
async fn a_colleagues_change_is_never_overwritten() {
    for (theirs, name) in [("4", "Done"), ("2", "In Progress")] {
        let (reader, _) = Reader::once(Data::scrum()).await;
        let status = json!({"id": theirs, "name": name});
        reader.fake.edit(|data| data.set(1, "status", status));

        let now = reader
            .jira
            .move_story(&to_status(1, TO_DO, &IN_PROGRESS))
            .await;

        assert_eq!(now, Err(PortError::Changed { now: name.into() }));
        assert_eq!(reader.status_of(1), theirs);
        assert_eq!(reader.changes(), Vec::<Value>::new());
    }
}

#[tokio::test(start_paused = true)]
async fn a_story_that_is_there_already_stays() {
    let (reader, _) = Reader::once(Data::scrum()).await;

    let now = reader.jira.move_story(&to_status(1, TO_DO, &[TO_DO])).await;

    assert_eq!(now, Ok(named_status(TO_DO, "To Do")));
    assert_eq!(reader.changes(), Vec::<Value>::new());
}

#[tokio::test(start_paused = true)]
async fn two_ways_ask_which_one() {
    let mut data = Data::scrum();
    add_way(
        &mut data,
        way("22", "Skip", Some("1"), ("3", "In\u{202e} Review")),
    );
    let (reader, _) = Reader::once(data).await;
    let mut change = to_status(1, TO_DO, &IN_PROGRESS);

    let asked = reader.jira.move_story(&change).await;

    let Err(PortError::Choose(options)) = asked else {
        panic!("{asked:?}");
    };
    let labels: Vec<&str> = options.iter().map(|x| x.label.as_str()).collect();
    assert_eq!(labels, ["Start (to In Progress)", "Skip (to In Review)"]);
    assert_eq!(reader.changes(), Vec::<Value>::new());
    change.via = Some(options[1].via.clone());
    let now = reader.jira.move_story(&change).await.expect("should move");
    assert_eq!(now.id.0, "3");
}

#[tokio::test(start_paused = true)]
async fn two_ways_to_one_status_have_plain_names() {
    let mut data = Data::scrum();
    add_way(&mut data, way("42", "Reject", None, ("4", "Done")));
    let (reader, _) = Reader::once(data).await;

    let asked = reader.jira.move_story(&to_status(1, TO_DO, &["4"])).await;

    let text = "Jira knows several ways: Finish, Reject.";
    assert_eq!(asked.expect_err("asks").to_string(), text);
}

/// The way exists in both statuses, but the user saw it in the first one only.
#[tokio::test(start_paused = true)]
async fn a_chosen_way_counts_only_for_its_status() {
    let mut data = Data::scrum();
    add_way(&mut data, way("42", "Reject", None, ("4", "Done")));
    let (reader, _) = Reader::once(data).await;
    let asked = reader.jira.move_story(&to_status(1, TO_DO, &["4"])).await;
    let Err(PortError::Choose(options)) = asked else {
        panic!("{asked:?}");
    };
    let status = json!({"id": "2", "name": "In Progress"});
    reader.fake.edit(|data| data.set(1, "status", status));
    let via = Some(options[1].via.clone());

    let change = StatusMove {
        via,
        ..to_status(1, "2", &["4"])
    };
    let moved = reader.jira.move_story(&change).await;

    let text = "The way that you chose for PAY-1 is gone. Move it again.";
    assert_eq!(moved, refused(text));
    assert_eq!(reader.changes(), Vec::<Value>::new());
}

#[tokio::test(start_paused = true)]
async fn no_way_says_so() {
    let (reader, _) = Reader::once(Data::scrum()).await;
    let looped = Way {
        looped: true,
        ..way("51", "Comment", Some("1"), ("3", "In Review"))
    };
    reader.fake.edit(|data| {
        data.writes.ways.retain(|x| x.id != "21");
        add_way(data, looped);
    });

    let moved = reader
        .jira
        .move_story(&to_status(1, TO_DO, &IN_PROGRESS))
        .await;

    let text = "Jira's workflow has no way from To Do to In Progress.";
    assert_eq!(moved, refused(text));
}

/// After a restart, the engine has stories before the first fetch is done.
#[tokio::test(start_paused = true)]
async fn without_a_fetch_the_board_is_read_for_the_name_of_the_target() {
    let reader = Reader::new(Data::scrum());
    reader.fake.edit(|data| data.writes.ways.clear());
    reader
        .fake
        .edit(|data| add_way(data, way("11", "Stop", None, ("1", "To Do"))));

    let moved = reader.jira.move_story(&to_status(1, TO_DO, &["4"])).await;

    let text = "Jira's workflow has no way from To Do to Done.";
    assert_eq!(moved, refused(text));
}

#[tokio::test(start_paused = true)]
async fn without_the_permission_there_is_no_way_at_all() {
    let (reader, _) = Reader::once(Data::scrum()).await;
    reader.fake.edit(|data| data.writes.can_move = false);

    let moved = reader
        .jira
        .move_story(&to_status(1, TO_DO, &IN_PROGRESS))
        .await;

    let text = "Jira offers you no way out of To Do. You may lack the permission to move stories.";
    assert_eq!(moved, refused(text));
}

#[tokio::test(start_paused = true)]
async fn at_a_change_at_the_same_moment_only_one_wins() {
    let same = "Someone else changed PAY-1 at the same moment, so it wasn't moved. Try again.";
    let too_late = "This transition is not valid.";
    let changed = PortError::Changed { now: "Done".into() };
    let refused = |text: &str| PortError::Refused(text.into());
    let (reader, _) = Reader::once(Data::scrum()).await;
    let theirs = json!({"fields": {"status": {"id": "4", "name": "Done"}}});
    let ours = json!({"fields": {"status": {"id": "1", "name": "To Do"}}});
    let change = to_status(1, TO_DO, &IN_PROGRESS);
    for (status, after, error) in [
        (409, &theirs, changed.clone()),
        (409, &ours, refused(same)),
        (400, &theirs, changed),
        (400, &ours, refused(too_late)),
    ] {
        let way = json!({"id": "21", "name": "Start", "to": {"id": "2", "name": "In Progress"}});
        reader.fake.edit(|data| {
            // The answers for a path are given one by one, whatever the method.
            data.once(WAYS, Reply::json(200, &json!({"transitions": [way]})));
            data.once(WAYS, Reply::error(status, too_late));
            data.once(STORY, Reply::json(200, &ours));
            data.once(STORY, Reply::json(200, after));
        });

        assert_eq!(reader.jira.move_story(&change).await, Err(error));
    }
}

/// An automation in Jira can move it on at once.
#[tokio::test(start_paused = true)]
async fn the_status_that_jira_has_afterwards_counts() {
    for (then, name) in [
        (
            Reply::json(
                200,
                &json!({"fields": {"status": {"id": "3", "name": "In Review"}}}),
            ),
            "In Review",
        ),
        (Reply::text(500, ""), "In Progress"),
    ] {
        let (reader, _) = Reader::once(Data::scrum()).await;
        let before = json!({"fields": {"status": {"id": "1", "name": "To Do"}}});
        reader.fake.edit(|data| {
            data.once(STORY, Reply::json(200, &before));
            data.once(STORY, then);
        });

        let now = reader
            .jira
            .move_story(&to_status(1, TO_DO, &IN_PROGRESS))
            .await;

        assert_eq!(now.expect("should move").name, name);
    }
}

#[tokio::test(start_paused = true)]
async fn a_story_without_a_readable_status_is_not_moved() {
    let (reader, _) = Reader::once(Data::scrum()).await;
    reader
        .fake
        .edit(|data| data.once(STORY, Reply::json(200, &json!({"fields": {}}))));

    let moved = reader
        .jira
        .move_story(&to_status(1, TO_DO, &IN_PROGRESS))
        .await;

    let text = "Jira didn't tell the status of the story.";
    assert_eq!(moved, Err(PortError::NotSent(text.into())));
}
