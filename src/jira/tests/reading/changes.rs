//! What others change in Jira.

use super::*;

#[tokio::test(start_paused = true)]
async fn a_change_shows_with_the_next_fetch() {
    let (reader, _) = Reader::with(Data::scrum()).await;
    assert_eq!(reader.next().await.data, None);
    reader
        .fake
        .edit(|data| data.set(2, "status", status("4", "Done")));

    let read = reader.next().await.data.expect("data");

    assert_eq!(find(&read, "10002").status.name, "Done");
    assert_eq!(order(&read, Some(1)), ["PAY-1", "PAY-2"]);
}

#[tokio::test(start_paused = true)]
async fn a_new_story_gets_its_place_at_once() {
    let (reader, _) = Reader::with(Data::scrum()).await;
    reader.fake.edit(|data| {
        data.add(5, Some(1));
        let new = data.remove(5);
        data.issues.insert(1, new);
    });

    let read = reader.next().await.data.expect("data");

    assert_eq!(order(&read, Some(1)), ["PAY-1", "PAY-5", "PAY-2"]);
}

#[tokio::test(start_paused = true)]
async fn a_story_moves_to_another_sprint_and_a_new_one() {
    let (reader, _) = Reader::with(Data::scrum()).await;
    reader.fake.edit(|data| {
        // Its time of the last update stays.
        data.issue(1).sprint = Some(9);
        let new = json!({"id": 9, "name": "Sprint 9", "state": "future"});
        data.sprints.push(new);
    });

    let read = reader.next().await.data.expect("data");

    assert_eq!(order(&read, Some(1)), ["PAY-2"]);
    assert_eq!(order(&read, Some(9)), ["PAY-1"]);
}

#[tokio::test(start_paused = true)]
async fn a_deleted_story_disappears_with_the_next_id_list() {
    let (reader, _) = Reader::with(Data::scrum()).await;
    reader.fake.edit(|data| {
        data.remove(1);
    });

    assert_eq!(reader.next().await.data, None, "nothing tells it yet");
    let read = reader.next().await.data.expect("data");

    assert_eq!(order(&read, Some(1)), ["PAY-2"]);
}

/// The story went to a project that the board doesn't show.
#[tokio::test(start_paused = true)]
async fn a_story_from_another_project_is_removed() {
    let (reader, _) = Reader::with(Data::scrum()).await;
    reader.fake.edit(|data| {
        data.set(4, "summary", json!("Elsewhere"));
        data.issue(4).key = "OPS-1".into();
    });

    reader.next().await;
    let read = reader.next().await.data.expect("data");

    assert!(order(&read, None).is_empty());
    assert_eq!(read.stories.len(), 3);
}

#[tokio::test(start_paused = true)]
async fn a_renamed_key_keeps_its_story() {
    let (reader, before) = Reader::with(Data::scrum()).await;
    // Even if this doesn't count as an update.
    reader.fake.edit(|data| {
        data.issue(1).key = "WEB-1".into();
        data.ids_have_keys = true;
    });

    reader.next().await;
    let read = reader.next().await.data.expect("data");

    assert_eq!(order(&read, Some(1)), ["WEB-1", "PAY-2"]);
    let old = find(&before, "10001").clone();
    let key = crate::domain::StoryKey("WEB-1".into());
    assert_eq!(*find(&read, "10001"), Story { key, ..old });
}

/// Jira's lists lag behind, but not for stories that are named.
#[tokio::test(start_paused = true)]
async fn our_own_change_is_read_without_delay() {
    let mut data = Data::scrum();
    data.page = 1;
    let (reader, _) = Reader::with(data).await;
    reader.fake.edit(|data| {
        data.lagging = Some(data.issues.clone());
        data.set(4, "status", status("2", "Coding"));
        data.issue(4).sprint = Some(1);
        data.set(2, "summary", json!("Lags"));
    });
    let changed = vec![IssueId("10004".into()), IssueId("x&jql=1".into())];
    let before = reader.fake.seen().len();

    let ask = Ask {
        changed,
        whole: false,
    };
    let fetched = reader.jira.fetch(&ask).await;

    let read = fetched.expect("should read").data.expect("data");
    assert_eq!(order(&read, Some(1)), ["PAY-1", "PAY-2", "PAY-4"]);
    assert!(order(&read, None).is_empty());
    assert_eq!(find(&read, "10004").status.name, "Coding");
    assert_eq!(find(&read, "10002").title, "Story 2");
    let seen = reader.fake.seen().split_off(before);
    let lists = seen.iter().filter(|x| x.url.path().starts_with(LISTS));
    let mut named = lists.map(|x| param(x, "reconcileIssues"));
    assert!(named.all(|ids| ids == ["10004"]), "on every page");
}
