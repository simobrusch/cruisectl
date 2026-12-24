//! Many stories, and fetches that take too long.

use tokio::time::timeout;

use super::*;

const TOO_LARGE: &str = "The board is too large to show everything. \
    Stories are missing in the backlog.";
const BACKLOG: &str = "/rest/software/1.0/board/7/backlog";
const SPRINT: &str = "/rest/software/1.0/board/7/sprint/1/issue";

/// A backlog of this many stories, on pages of one story.
fn long_backlog(stories: u64) -> Data {
    let mut data = Data::scrum();
    data.page = 1;
    for number in 5..=stories + 3 {
        data.add(number, None);
        // They are no news.
        data.issue(number).updated = jiff::Timestamp::UNIX_EPOCH;
    }
    data
}

#[tokio::test(start_paused = true)]
async fn an_endless_list_is_cut() {
    let reader = Reader::new(long_backlog(110));

    let first = reader.jira.fetch(&Ask::everything()).await;
    let later = reader.next().await;

    let first = first.expect("should read");
    assert_eq!(first.problems, [TOO_LARGE]);
    let backlog = [crate::ports::Part::Stories(None)];
    assert_eq!(
        (&first.cut[..], &later.cut[..]),
        (&backlog[..], &backlog[..])
    );
    assert_eq!(order(&first.data.expect("data"), None).len(), 100);
    assert_eq!((later.data, later.problems), (None, vec![TOO_LARGE.into()]));
}

/// More IDs than stories fit on a page.
#[tokio::test(start_paused = true)]
async fn a_cut_list_grows_by_one_batch_at_a_time() {
    let reader = Reader::new(long_backlog(250));
    let first = reader.jira.fetch(&Ask::everything()).await;
    assert_eq!(first.expect("should read").problems, [TOO_LARGE]);
    reader.fake.edit(|data| data.page = 1000);

    let more = reader.next().await;
    reader.next().await;
    let all = reader.next().await;

    assert_eq!(more.problems, [TOO_LARGE]);
    assert_eq!(order(&more.data.expect("data"), None).len(), 200);
    assert_eq!((all.problems, all.cut), (Vec::new(), Vec::new()));
    assert_eq!(order(&all.data.expect("data"), None).len(), 250);
    let seen = reader.fake.seen();
    let batches = seen.iter().filter(|x| x.method == "POST");
    assert_eq!(batches.count(), 2);
}

/// The engine gives up a fetch that takes too long.
#[tokio::test(start_paused = true)]
async fn a_fetch_given_up_halfway_helps_the_next_one() {
    let reader = Reader::new(Data::scrum());
    let slow = page(&[4], None).after(Duration::from_secs(15));
    reader.fake.edit(|data| data.once(BACKLOG, slow));
    let everything = Ask::everything();
    let short = timeout(Duration::from_secs(5), reader.jira.fetch(&everything));
    assert!(short.await.is_err());
    reader
        .fake
        .edit(|data| data.set(1, "summary", json!("Meanwhile")));
    let before = reader.fake.seen().len();

    let fetched = reader.jira.fetch(&everything).await.expect("should read");

    let read = fetched.data.expect("data");
    assert_eq!(read.stories.len(), 4);
    assert_eq!(find(&read, "10001").title, "Meanwhile");
    let seen = reader.fake.seen().split_off(before);
    let is_full = |x: &&Seen| param(x, "jql").is_empty() && !is_for_ids(x);
    let lists = seen.iter().filter(|x| x.url.path().starts_with(LISTS));
    let full: Vec<_> = lists.filter(is_full).map(|x| x.url.path()).collect();
    assert_eq!(full, [BACKLOG], "the others were read before");
}

/// "Nothing changed" is about the last answer, not about the last reading.
#[tokio::test(start_paused = true)]
async fn what_a_given_up_fetch_saw_is_still_news() {
    let (reader, _) = Reader::with(Data::scrum()).await;
    reader.fake.edit(|data| {
        data.set(1, "summary", json!("New"));
        data.once(BACKLOG, page(&[], None).after(Duration::from_secs(15)));
    });
    let changes = Ask::default();
    let short = timeout(Duration::from_secs(5), reader.jira.fetch(&changes));
    assert!(short.await.is_err());
    // So far away that the change isn't told again.
    advance(Duration::from_secs(10 * 60)).await;
    reader.fake.edit(|data| {
        data.issue(1).updated = jiff::Timestamp::UNIX_EPOCH;
    });

    let read = reader.next().await.data.expect("data");

    assert_eq!(find(&read, "10001").title, "New");
}

#[tokio::test(start_paused = true)]
async fn more_than_fifty_changed_stories_are_all_named() {
    let mut data = Data::scrum();
    for number in 5..=130 {
        data.add(number, None);
    }
    let (reader, _) = Reader::with(data).await;
    reader.fake.edit(|data| {
        data.lagging = Some(data.issues.clone());
        for number in 5..=125 {
            data.set(number, "summary", json!("Planned"));
            data.issue(number).sprint = Some(1);
        }
        let moved = data.remove(2);
        data.issues.push(moved);
        data.set(126, "summary", json!("Lags"));
    });
    let mut changed: Vec<_> = (5..=125)
        .map(|id| IssueId((10_000 + id).to_string()))
        .collect();
    changed.push(IssueId("10002".into()));
    let ask = Ask {
        changed,
        whole: false,
    };
    let before = reader.fake.seen().len();

    let fetched = reader.jira.fetch(&ask).await.expect("should read");

    let read = fetched.data.expect("data");
    let mut expected = vec!["PAY-1".to_string()];
    expected.extend((5..=125).map(|number| format!("PAY-{number}")));
    expected.push("PAY-2".into());
    assert_eq!(order(&read, Some(1)), expected);
    assert_eq!(
        order(&read, None),
        [
            "PAY-4", "PAY-126", "PAY-127", "PAY-128", "PAY-129", "PAY-130"
        ]
    );
    assert_eq!(find(&read, "10125").title, "Planned");
    assert_eq!(find(&read, "10126").title, "Story 126");
    let seen = reader.fake.seen().split_off(before);
    let named = seen.iter().filter(|x| x.url.path() == SPRINT);
    let named: Vec<_> = named.map(|x| param(x, "reconcileIssues").len()).collect();
    assert_eq!(named, [50, 50, 22, 50, 50, 22]);
}
