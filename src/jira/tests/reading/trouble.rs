//! When a part doesn't work.

use super::*;
use crate::ports::LoginProblem;

#[tokio::test(start_paused = true)]
async fn one_failing_list_keeps_its_old_stories_and_names_the_list() {
    let (reader, _) = Reader::with(Data::scrum()).await;
    reader.break_list("backlog", trouble());
    reader
        .fake
        .edit(|data| data.set(1, "summary", json!("New")));

    let fetched = reader.next().await;

    let text = "Could not update the backlog: \
                Jira has a problem (error 500). Try again later.";
    assert_eq!(fetched.problems, [text]);
    let read = fetched.data.expect("data");
    assert_eq!(find(&read, "10001").title, "New");
    assert_eq!(order(&read, None), ["PAY-4"]);

    // What changed meanwhile isn't missed.
    advance(Duration::from_secs(10 * 60)).await;
    reader
        .fake
        .edit(|data| data.set(4, "summary", json!("Late")));
    for _ in 0..3 {
        advance(Duration::from_secs(5 * 60)).await;
        assert_eq!(reader.next().await.problems, [text]);
    }
    reader.fake.edit(|data| data.broken.clear());
    let fetched = reader.next().await;
    assert_eq!(fetched.problems, Vec::<String>::new());
    assert_eq!(find(&fetched.data.expect("data"), "10004").title, "Late");
}

/// It must not stay in the old list just because that one is old.
#[tokio::test(start_paused = true)]
async fn a_story_leaves_a_list_that_fails() {
    let (reader, _) = Reader::with(Data::scrum()).await;
    reader.break_list("sprint/1/issue", trouble());
    reader.fake.edit(|data| {
        let now = data.clock.now();
        let issue = data.issue(1);
        (issue.sprint, issue.updated) = (None, now);
    });

    let read = reader.next().await.data.expect("data");

    assert_eq!(order(&read, Some(1)), ["PAY-2"]);
    assert_eq!(order(&read, None), ["PAY-1", "PAY-4"]);
}

#[tokio::test(start_paused = true)]
async fn a_strange_answer_is_not_an_empty_list() {
    let (reader, _) = Reader::with(Data::scrum()).await;
    reader.break_list("backlog", Reply::json(200, &json!({"ok": true})));

    reader.next().await;
    let fetched = reader.next().await;

    assert_eq!(fetched.data, None);
    let text = "Could not update the backlog: Jira's answer has an unexpected form. \
                Try again later, or look for a newer version of cruisectl.";
    assert_eq!(fetched.problems, [text]);
}

#[tokio::test(start_paused = true)]
async fn a_rejected_login_or_a_busy_jira_ends_the_fetch() {
    for path in [
        "/rest/agile/1.0/board/7/configuration",
        "/rest/api/3/mypermissions",
        "/rest/agile/1.0/board/7/sprint",
        "/rest/software/1.0/board/7/backlog",
    ] {
        for is_busy in [false, true] {
            let reply = if is_busy {
                Reply::error(429, "Slow down.").header("Retry-After", "60")
            } else {
                Reply::text(401, "")
            };
            let (reader, _) = Reader::with(Data::scrum()).await;
            // The board is due again too.
            advance(Duration::from_secs(60 * 60)).await;
            reader.fake.edit(|data| {
                data.broken.insert(path.into(), reply);
            });

            let error = reader.try_next().await.expect_err("should fail");

            match error {
                PortError::Busy { .. } => assert!(is_busy, "{path}"),
                error => assert_eq!(error, PortError::Login(LoginProblem::Rejected), "{path}"),
            }
        }
    }
}

#[tokio::test(start_paused = true)]
async fn after_an_error_nothing_is_missed() {
    let (reader, _) = Reader::with(Data::scrum()).await;
    reader
        .fake
        .edit(|data| data.set(1, "summary", json!("New")));
    reader.break_list("backlog", Reply::text(401, ""));
    for _ in 0..3 {
        advance(Duration::from_secs(5 * 60)).await;
        assert!(reader.try_next().await.is_err());
    }
    reader.fake.edit(|data| data.broken.clear());

    let read = reader.next().await.data.expect("data");

    assert_eq!(find(&read, "10001").title, "New");
}

#[tokio::test(start_paused = true)]
async fn without_a_network_the_fetch_fails() {
    let reader = Reader::new(Data::scrum());
    reader.fake.disappear();

    assert_eq!(reader.try_next().await, Err(PortError::Offline));
}

/// Then the data is as old as the last fetch that worked.
#[tokio::test(start_paused = true)]
async fn if_all_lists_fail_so_does_the_fetch() {
    let (reader, _) = Reader::with(Data::scrum()).await;
    for list in ["backlog", "sprint/1/issue", "sprint/2/issue"] {
        reader.break_list(list, trouble());
    }

    let error = reader.try_next().await.expect_err("should fail");

    let text = "Jira has a problem (error 500). Try again later.";
    assert_eq!(error, PortError::NoAnswer(text.into()));
}

#[tokio::test(start_paused = true)]
async fn sprints_and_columns_stay_if_they_fail() {
    let (reader, before) = Reader::with(Data::scrum()).await;
    advance(Duration::from_secs(60 * 60)).await;
    reader.fake.edit(|data| {
        for part in ["configuration", "sprint"] {
            let path = format!("/rest/agile/1.0/board/7/{part}");
            data.broken.insert(path, trouble());
        }
    });

    let fetched = reader.next().await;

    assert_eq!(fetched.data, Some(before));
    let why = "Jira has a problem (error 500). Try again later.";
    let expected = [
        format!("Could not update the columns of the board: {why}"),
        format!("Could not update the list of sprints: {why}"),
    ];
    assert_eq!(fetched.problems, expected);
    let fresh = Reader::new(Data::scrum());
    let path = "/rest/agile/1.0/board/7/sprint";
    fresh.fake.on("GET", SITE, path, trouble());
    assert!(fresh.jira.fetch(&Ask::everything()).await.is_err());
}

#[tokio::test(start_paused = true)]
async fn changing_jira_is_refused_for_now() {
    use crate::domain::{Spot, StatusId, StoryKey};
    use crate::ports::{Place, RankMove, SprintMove, StatusMove};
    let reader = Reader::new(Data::scrum());
    let (id, key) = (IssueId("10001".into()), StoryKey("PAY-1".into()));
    let to_status = StatusMove {
        id: id.clone(),
        key: key.clone(),
        expected: StatusId("1".into()),
        to: vec![StatusId("2".into())],
        via: None,
        fields: Vec::new(),
    };
    let to_place = RankMove {
        id,
        key: key.clone(),
        place: Place::After(key),
        expected: Spot::default(),
    };
    let to_sprint = SprintMove {
        stories: Vec::new(),
        to: None,
    };

    let errors = [
        reader.jira.move_story(&to_status).await.err(),
        reader.jira.rank(&to_place).await.err(),
        reader.jira.set_sprint(&to_sprint).await.err(),
    ];

    let text = "cruisectl can't change anything in Jira yet. Use your browser for this.";
    assert_eq!(
        errors,
        [(); 3].map(|()| Some(PortError::Refused(text.into())))
    );
    assert!(reader.fake.seen().is_empty());
}
