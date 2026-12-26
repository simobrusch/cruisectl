//! Stories that move while the lists are read.

use super::*;

fn list(name: &str) -> String {
    format!("{LISTS}/{name}")
}

#[tokio::test(start_paused = true)]
async fn a_story_in_two_readable_lists_is_asked_for_again() {
    let (reader, _) = Reader::with(Data::scrum()).await;
    reader.fake.edit(|data| {
        // The sprint told its stories before PAY-2 went to the backlog.
        data.once(&list("sprint/1/issue"), page(&[], None));
        data.once(&list("sprint/1/issue"), page(&[1, 2], None));
        let now = data.clock.now();
        let issue = data.issue(2);
        (issue.sprint, issue.updated) = (None, now);
    });

    let read = reader.next().await.data.expect("another time of PAY-2");
    let first = order(&read, Some(1));
    assert_eq!(first, ["PAY-1", "PAY-2"], "the first list wins for now");
    let read = reader.next().await.data.expect("data");

    assert_eq!(order(&read, Some(1)), ["PAY-1"]);
    assert_eq!(order(&read, None), ["PAY-2", "PAY-4"]);
}

/// Both lists of such a board have the same stories, which is no reason to ask.
#[tokio::test(start_paused = true)]
async fn a_backlog_beside_the_whole_board_is_no_doubt() {
    let (reader, _) = Reader::with(Data::kanban_with_backlog()).await;

    let requests = reader.requests_of_next().await;

    assert!(!requests.iter().any(is_for_ids));
}

/// The lists lag behind, and tell the truth only about stories that are named.
#[tokio::test(start_paused = true)]
async fn a_story_in_no_list_is_asked_for_by_name() {
    let (reader, _) = Reader::with(Data::scrum()).await;
    reader.fake.edit(|data| {
        let mut lagging = data.issues.clone();
        lagging.retain(|x| x.id != 10_004);
        data.lagging = Some(lagging);
    });

    reader.next().await;
    let before = reader.fake.seen().len();
    let fetched = reader.next().await;

    assert_eq!(fetched.data, None, "nothing is lost");
    let seen = reader.fake.seen().split_off(before);
    let named: Vec<_> = seen
        .iter()
        .flat_map(|x| param(x, "reconcileIssues"))
        .collect();
    assert_eq!(named, ["10004"; 3]);
}

#[tokio::test(start_paused = true)]
async fn after_the_first_fetch_the_ids_are_checked() {
    let (reader, _) = Reader::once(Data::scrum()).await;

    let requests = reader.requests_of_next().await;

    assert_eq!(requests.iter().filter(|x| is_for_ids(x)).count(), 3);
}

#[tokio::test(start_paused = true)]
async fn a_completed_sprint_leaves_its_open_stories() {
    let mut data = Data::scrum();
    data.set(1, "status", status("4", "Done"));
    let (reader, _) = Reader::with(data).await;
    reader.fake.edit(|data| {
        data.lagging = Some(data.issues.clone());
        data.sprints[0]["state"] = json!("closed");
        data.issue(2).sprint = None;
        // The backlog doesn't know yet that PAY-2 is there.
        let lagging = data.lagging.as_mut().expect("stories");
        lagging.retain(|x| x.id != 10_002);
    });

    let read = reader.next().await.data.expect("data");

    assert_eq!(read.sprints.len(), 1);
    assert_eq!(order(&read, None), ["PAY-2", "PAY-4"]);
    assert_eq!(read.stories.len(), 3, "PAY-1 is done");
}

/// The list of sprints still has it, but not its stories.
#[tokio::test(start_paused = true)]
async fn a_sprint_deleted_during_a_fetch_keeps_its_stories() {
    let (reader, before) = Reader::with(Data::scrum()).await;
    reader.fake.edit(|data| {
        let old = json!({"values": data.sprints, "isLast": true});
        data.once("/rest/agile/1.0/board/7/sprint", Reply::json(200, &old));
        data.sprints.pop();
    });

    let during = reader.next().await;
    let after = reader.next().await;

    assert_eq!(during.data, Some(before));
    assert_eq!(during.problems.len(), 1);
    assert!(during.problems[0].starts_with("Could not update \"Sprint 2\": "));
    let read = after.data.expect("data");
    assert_eq!((read.sprints.len(), after.problems.len()), (1, 0));
    assert_eq!(order(&read, None), ["PAY-3", "PAY-4"]);
}

/// Jira's index can be minutes behind.
#[tokio::test(start_paused = true)]
async fn a_change_that_shows_up_late_is_seen() {
    let (reader, _) = Reader::with(Data::scrum()).await;
    advance(Duration::from_secs(4 * 60)).await;
    reader.next().await;
    reader.fake.edit(|data| {
        let earlier = data.clock.now() - Duration::from_secs(4 * 60);
        data.set(1, "summary", json!("Late"));
        data.issue(1).updated = earlier;
    });

    let read = reader.next().await.data.expect("data");

    assert_eq!(find(&read, "10001").title, "Late");
}
