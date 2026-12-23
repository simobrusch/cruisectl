//! Stories that a list no longer has, or of which only the ID is known.

use tokio::time::timeout;

use super::*;

const BACKLOG: &str = "/rest/software/1.0/board/7/backlog";
const BULK: &str = "/rest/api/3/issue/bulkfetch";

impl Reader {
    /// A new story in the backlog that only the list of IDs tells about.
    fn add_silently(&self, number: u64) {
        self.fake.edit(|data| {
            data.add(number, None);
            data.issue(number).updated = jiff::Timestamp::UNIX_EPOCH;
        });
    }

    fn remove(&self, numbers: std::ops::Range<u64>) {
        self.fake.edit(|data| {
            for number in numbers {
                data.remove(number);
            }
        });
    }

    fn break_bulk(&self, reply: Reply) {
        self.fake.edit(|data| {
            data.broken.insert(BULK.into(), reply);
        });
    }
}

/// A board with so many more stories in the backlog, from PAY-5 on.
async fn with_backlog(stories: u64) -> Reader {
    let mut data = Data::scrum();
    data.page = 5000;
    for number in 5..5 + stories {
        data.add(number, None);
    }
    let (reader, _) = Reader::with(data).await;
    advance(PAUSE).await;
    reader
}

/// How often the backlog was read in full.
fn full_readings(seen: &[Seen]) -> usize {
    let lists = seen.iter().filter(|x| x.url.path() == BACKLOG);
    let full = lists.filter(|x| param(x, "jql").is_empty() && !is_for_ids(x));
    full.count()
}

#[tokio::test(start_paused = true)]
async fn many_lost_stories_take_no_more_requests_than_a_few() {
    let mut counts = Vec::new();
    for lost in [50, 1000] {
        let reader = with_backlog(lost).await;
        reader.remove(5..5 + lost);

        let before = reader.fake.seen().len();
        let read = reader.next().await.data.expect("data");

        assert_eq!(order(&read, None), ["PAY-4"]);
        counts.push(reader.fake.seen().len() - before);
    }
    assert!(counts[1] <= counts[0], "{counts:?}");
}

/// As when many stories move from one list to another meanwhile.
#[tokio::test(start_paused = true)]
async fn many_lost_stories_are_looked_for_once_more() {
    let reader = with_backlog(60).await;
    reader.fake.edit(|data| {
        data.once(BACKLOG, page(&[], None));
        data.once(BACKLOG, page(&[4], None));
    });

    assert_eq!(reader.next().await.data, None);
}

/// So many can't be named, so the lists may still lag behind when they are read
/// once more. The next fetch has another look, and those after it don't.
#[tokio::test(start_paused = true)]
async fn after_many_lost_stories_the_next_fetch_checks_the_ids_once() {
    let reader = with_backlog(60).await;
    reader.fake.edit(|data| {
        for issue in &mut data.issues {
            issue.updated = jiff::Timestamp::UNIX_EPOCH;
        }
        for _ in 0..3 {
            data.once(BACKLOG, page(&[4], None));
        }
    });
    let read = reader.next().await.data.expect("data");
    assert_eq!(order(&read, None), ["PAY-4"], "nobody can tell yet");

    let read = reader.next().await.data.expect("data");

    assert_eq!(order(&read, None).len(), 61);
    assert!(!reader.requests_of_next().await.iter().any(is_for_ids));
}

#[tokio::test(start_paused = true)]
async fn a_fetch_that_was_cut_off_does_not_look_for_the_same_stories_again() {
    for lost in [1, 60] {
        let reader = with_backlog(lost).await;
        reader.remove(5..5 + lost);
        reader.fake.edit(|data| {
            data.once(BACKLOG, page(&[], None));
            data.once(BACKLOG, page(&[4], None));
            data.once(BACKLOG, page(&[4], None).after(Duration::from_secs(15)));
        });
        advance(PAUSE).await;
        let ask = Ask::default();
        let short = timeout(Duration::from_secs(5), reader.jira.fetch(&ask)).await;
        assert!(short.is_err());

        let seen = reader.requests_of_next().await;

        let lists = seen.iter().filter(|x| x.url.path() == BACKLOG);
        assert_eq!(lists.filter(|x| is_for_ids(x)).count(), 1, "{lost} lost");
    }
}

/// What was looked for belongs to one answer only.
#[tokio::test(start_paused = true)]
async fn a_story_that_is_lost_again_is_looked_for_again() {
    let reader = with_backlog(1).await;
    let lags = || {
        reader.fake.edit(|data| {
            data.once(BACKLOG, page(&[], None));
            data.once(BACKLOG, page(&[4], None));
        });
    };
    for _ in 0..2 {
        lags();
        assert_eq!(reader.next().await.data, None);
        advance(PAUSE).await;
    }
}

#[tokio::test(start_paused = true)]
async fn single_stories_are_asked_for_again_while_jira_is_busy() {
    for status in [429, 503] {
        let (reader, _) = Reader::with(Data::scrum()).await;
        advance(PAUSE).await;
        reader.add_silently(5);
        reader.fake.edit(|data| {
            let busy = Reply::error(status, "Slow down.").header("Retry-After", "2");
            data.once(BULK, busy);
        });
        let before = reader.fake.seen().len();

        let fetched = reader.next().await;

        let seen = reader.fake.seen().split_off(before);
        assert_eq!(full_readings(&seen), 0);
        let batches: Vec<_> = seen.iter().filter(|x| x.url.path() == BULK).collect();
        assert_eq!(batches.len(), 2);
        assert!(batches[1].at - batches[0].at >= Duration::from_secs(2));

        assert_eq!(fetched.problems, Vec::<String>::new());
        let read = fetched.data.expect("data");
        assert_eq!(order(&read, None), ["PAY-4", "PAY-5"]);
    }
}

#[tokio::test(start_paused = true)]
async fn if_single_stories_are_refused_their_list_is_read_in_full_once_an_hour() {
    for status in [400, 500] {
        let (reader, _) = Reader::with(Data::scrum()).await;
        advance(PAUSE).await;
        reader.break_bulk(Reply::error(status, "Odd."));
        reader.add_silently(5);
        let before = reader.fake.seen().len();

        let fetched = reader.next().await;

        assert_eq!(fetched.problems, Vec::<String>::new());
        let read = fetched.data.expect("data");
        assert_eq!(order(&read, None), ["PAY-4", "PAY-5"]);
        let seen = reader.fake.seen().split_off(before);
        assert_eq!(full_readings(&seen), 1);
        let sprints = seen.iter().filter(|x| x.url.path().ends_with("/issue"));
        let is_short = |x: &Seen| is_for_ids(x) || !param(x, "jql").is_empty();
        assert!(sprints.into_iter().all(is_short), "only that list");

        // The next one has to wait, and the user knows.
        advance(PAUSE).await;
        reader.add_silently(6);
        let before = reader.fake.seen().len();
        for _ in 0..3 {
            let problems = reader.next().await.problems;
            assert_eq!(problems.len(), 1);
            assert!(problems[0].starts_with("Could not update the backlog: "));
        }
        assert_eq!(full_readings(&reader.fake.seen().split_off(before)), 0);

        // The usual full reading comes before the hour is over.
        advance(Duration::from_secs(50 * 60)).await;
        assert_eq!(reader.next().await.problems, Vec::<String>::new());
        advance(Duration::from_secs(10 * 60)).await;
        reader.add_silently(7);
        let fetched = reader.next().await;
        assert_eq!(fetched.problems, Vec::<String>::new());
        let read = fetched.data.expect("data");
        assert_eq!(order(&read, None), ["PAY-4", "PAY-5", "PAY-6", "PAY-7"]);
    }
}

/// A longer request would only be silent for longer.
#[tokio::test(start_paused = true)]
async fn silence_about_single_stories_leads_to_no_full_reading() {
    let (reader, _) = Reader::with(Data::scrum()).await;
    advance(PAUSE).await;
    reader.break_bulk(trouble().after(Duration::from_secs(600)));
    reader.add_silently(5);
    let before = reader.fake.seen().len();

    let problems = reader.next().await.problems;

    assert_eq!(problems.len(), 1);
    assert!(problems[0].starts_with("Could not update the backlog: "));
    assert_eq!(full_readings(&reader.fake.seen().split_off(before)), 0);
}

#[tokio::test(start_paused = true)]
async fn a_story_that_jira_fails_to_tell_about_is_a_problem() {
    let (reader, _) = Reader::with(Data::scrum()).await;
    advance(PAUSE).await;
    reader.add_silently(5);
    reader.fake.edit(|data| {
        let errors = json!([{"id": "10005", "errorMessage": "Too much."}]);
        let reply = json!({"issues": [], "issueErrors": errors});
        data.once(BULK, Reply::json(200, &reply));
    });

    let fetched = reader.next().await;
    let after = reader.next().await;

    let text = "Could not update the backlog: Jira left out some stories. Try again later.";
    assert_eq!(fetched.problems, [text]);
    assert_eq!(after.problems, Vec::<String>::new());
    let read = after.data.expect("data");
    assert_eq!(order(&read, None), ["PAY-4", "PAY-5"]);
}

/// An error 500 is an answer. Only silence says that Jira can't be reached.
#[tokio::test(start_paused = true)]
async fn trouble_with_single_stories_is_no_silence() {
    let (reader, _) = Reader::with(Data::kanban()).await;
    advance(PAUSE).await;
    reader.break_bulk(trouble());
    reader.add_silently(5);
    reader.next().await;
    advance(PAUSE).await;
    reader.add_silently(6);
    assert_eq!(reader.next().await.problems.len(), 1);
    reader.break_list("issue", trouble().after(Duration::from_secs(600)));

    let error = reader.try_next().await.expect_err("should fail");

    assert!(matches!(error, PortError::NoAnswer(_)));
    assert!(!error.to_string().contains("500"), "{error}");
}
