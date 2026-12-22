//! How often what is read.

use super::*;

#[tokio::test(start_paused = true)]
async fn a_normal_sync_asks_for_little() {
    let (reader, _) = Reader::with(Data::scrum()).await;
    // The sprints, and what changed in three lists.
    let short = reader.requests_of_next().await;
    assert_eq!(short.len(), 4);
    assert!(!short.iter().any(is_for_ids));
    let mut jql = short.iter().flat_map(|x| param(x, "jql"));
    assert!(jql.all(|x| x == "updated >= \"-5m\""));

    // Every second time also the IDs of these lists.
    let long = reader.requests_of_next().await;
    assert_eq!(long.len(), 7);
    assert_eq!(long.iter().filter(|x| is_for_ids(x)).count(), 3);
    assert_eq!(reader.requests_of_next().await.len(), 4);
}

#[tokio::test(start_paused = true)]
async fn a_new_rank_shows_within_a_minute_even_if_updated_stays() {
    let (reader, _) = Reader::with(Data::scrum()).await;
    reader.next().await;
    reader.next().await;
    reader.fake.edit(|data| data.issues.swap(0, 1));

    reader.next().await;
    let read = reader.next().await.data.expect("data");

    assert_eq!(order(&read, Some(1)), ["PAY-2", "PAY-1"]);
}

#[tokio::test(start_paused = true)]
async fn after_a_sleeping_laptop_nothing_is_missed() {
    // After the short sleep the changes are enough, after the long one not.
    for (minutes, jql) in [(30, Some("updated >= \"-35m\"")), (8 * 60, None)] {
        let (reader, _) = Reader::with(Data::scrum()).await;
        reader.clock.sleep(Duration::from_secs(60));
        reader
            .fake
            .edit(|data| data.set(1, "summary", json!("By night")));
        reader.clock.sleep(Duration::from_secs((minutes - 1) * 60));
        let before = reader.fake.seen().len();

        let read = reader.next().await.data.expect("data");

        assert_eq!(find(&read, "10001").title, "By night");
        let seen = reader.fake.seen().split_off(before);
        let lists = seen.iter().filter(|x| x.url.path().starts_with(LISTS));
        let mut lists = lists.filter(|x| !is_for_ids(x));
        assert!(lists.all(|x| param(x, "jql").first().map(String::as_str) == jql));
    }
}

#[tokio::test(start_paused = true)]
async fn everything_is_read_again_after_45_minutes() {
    let (reader, _) = Reader::with(Data::scrum()).await;
    reader.fake.edit(|data| {
        // Something we would not notice otherwise.
        data.issue(1).fields["summary"] = json!("Silent");
    });

    for _ in 0..44 {
        advance(Duration::from_secs(40)).await;
        assert_eq!(reader.next().await.data, None);
    }
    advance(Duration::from_secs(60)).await;
    let read = reader.next().await.data.expect("data");

    assert_eq!(find(&read, "10001").title, "Silent");
}

#[tokio::test(start_paused = true)]
async fn the_board_is_read_every_hour() {
    let (reader, _) = Reader::with(Data::scrum()).await;
    reader
        .fake
        .edit(|data| data.columns[0]["name"] = json!("Open"));

    assert_eq!(reader.next().await.data, None);
    advance(Duration::from_secs(60 * 60)).await;
    let read = reader.next().await.data.expect("data");

    assert_eq!(read.columns[0].name, "Open");
}

/// The caller may have missed the last answer.
#[tokio::test(start_paused = true)]
async fn who_needs_everything_gets_it_unchanged() {
    let (reader, first) = Reader::with(Data::scrum()).await;

    let before = reader.fake.seen().len();
    let again = reader.jira.fetch(&Ask::everything()).await;

    assert_eq!(again.expect("should read").data, Some(first));
    let seen = reader.fake.seen().split_off(before);
    let mut jql = seen.iter().flat_map(|x| param(x, "jql"));
    assert_eq!(jql.next(), None, "it reads all stories again");
}
