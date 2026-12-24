//! How long the client waits when Jira is busy.

use std::time::Duration;

use jiff::Timestamp;

use super::*;
use crate::jira::wait::{Next, next};

fn busy(status: u16) -> Reply {
    Reply::error(status, "Too many requests.")
}

fn asking_for(pause: &str) -> Reply {
    busy(429).header("Retry-After", pause)
}

fn in_seconds(seconds: i64) -> String {
    let time = Timestamp::now() + Duration::from_secs(seconds.try_into().expect("later"));
    time.strftime("%a, %d %b %Y %H:%M:%S GMT").to_string()
}

/// The pauses between the requests, in seconds.
fn pauses(fake: &Fake) -> Vec<f64> {
    let seen = fake.seen();
    let pause = |pair: &[super::super::fake::Seen]| (pair[1].at - pair[0].at).as_secs_f64();
    seen.windows(2).map(pause).collect()
}

/// In how many seconds Jira may be asked again.
fn busy_seconds(error: &PortError) -> i64 {
    let PortError::Busy { until } = error else {
        panic!("{error:?}");
    };
    // The clock went on since the answer came.
    (until.as_second() - Timestamp::now().as_second()) + 1
}

#[tokio::test(start_paused = true)]
async fn waiting_follows_retry_after() {
    for status in [429, 503] {
        let replies = vec![
            busy(status).header("Retry-After", "3"),
            busy(status).header("Retry-After", "10"),
            named("Alex"),
        ];

        let (result, fake) = read(STORY, replies).await;

        assert_eq!(result.expect("should read").name, "Alex");
        let pauses = pauses(&fake);
        // Never earlier, and a little later, so that not all come at once.
        assert!((3.0..4.01).contains(&pauses[0]), "{pauses:?}");
        assert!((10.0..11.01).contains(&pauses[1]), "{pauses:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_long_pause_is_not_waited_for() {
    let (result, fake) = read(STORY, vec![busy(429).header("Retry-After", "90")]).await;

    let seconds = busy_seconds(&result.expect_err("should fail"));
    assert!((89..=91).contains(&seconds), "{seconds}");
    assert_eq!(fake.seen().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_nonsensical_pause_does_not_stop_us_for_good() {
    let reply = busy(429).header("Retry-After", &u64::MAX.to_string());

    let (result, _fake) = read(STORY, vec![reply]).await;

    let seconds = busy_seconds(&result.expect_err("should fail"));
    assert!(seconds <= 5 * 60 + 1, "{seconds}");
}

#[tokio::test(start_paused = true)]
async fn every_way_to_ask_for_a_pause_is_understood() {
    let long_ago = "Wed, 21 Oct 2015 07:28:00 GMT";
    // The date has whole seconds and may be up to one shorter.
    for (asked, shortest, longest) in [
        ("1.5", 1.5, 2.6),
        ("0", 1.0, 2.1),
        ("0.2", 1.0, 2.1),
        (long_ago, 1.0, 2.1),
        (&in_seconds(8), 6.0, 9.1),
    ] {
        let (result, fake) = read(STORY, vec![asking_for(asked), named("Alex")]).await;

        assert_eq!(result.expect("should read").name, "Alex");
        let pause = pauses(&fake)[0];
        assert!((shortest..longest).contains(&pause), "{asked}: {pause}");
    }

    let digits = "9".repeat(40);
    for (asked, seconds) in [
        (&*in_seconds(120), 120),
        (&in_seconds(600), 300),
        (&digits, 300),
        ("1e9", 16),
    ] {
        let (result, _fake) = read(STORY, vec![asking_for(asked)]).await;

        let found = busy_seconds(&result.expect_err("should fail"));
        assert!((found - seconds).abs() <= 2, "{asked}: {found}");
    }
}

/// The clock of this computer can be wrong, but not both of Jira's times.
#[tokio::test(start_paused = true)]
async fn a_time_counts_from_the_time_of_the_answer() {
    let reply = |until: &str| asking_for(until).header("Date", "Wed, 21 Oct 2015 07:28:00 GMT");
    let short = reply("Wed, 21 Oct 2015 07:28:07 GMT");
    let long = reply("Wed, 21 Oct 2015 07:29:00 GMT");

    let (result, fake) = read(STORY, vec![short, long]).await;

    let pause = pauses(&fake)[0];
    assert!((7.0..8.01).contains(&pause), "{pause}");
    let seconds = busy_seconds(&result.expect_err("should fail"));
    assert!((59..=61).contains(&seconds), "{seconds}");
}

#[tokio::test(start_paused = true)]
async fn one_answer_stops_nothing_for_longer_than_five_minutes() {
    let fake = Fake::start();
    fake.on("GET", SITE, BOARD, asking_for("86400"));
    fake.on("GET", SITE, STORY, named("Alex"));
    let client = client(&fake);
    let ask = || client.get::<Named>(STORY, &[]);

    let first = client.get::<Named>(BOARD, &[]).await;
    tokio::time::sleep(Duration::from_secs(280)).await;
    let early = ask().await;
    tokio::time::sleep(Duration::from_secs(20)).await;
    let later = ask().await;

    assert!(matches!(first, Err(PortError::Busy { .. })));
    assert!(matches!(early, Err(PortError::Busy { .. })), "{early:?}");
    assert_eq!(later.expect("should ask again").name, "Alex");
}

/// The success was on its way already when Jira asked for the pause.
#[tokio::test(start_paused = true)]
async fn an_earlier_success_does_not_end_the_pause() {
    let fake = Fake::start();
    let slow = named("Alex").after(Duration::from_secs(1));
    fake.on("GET", SITE, STORY, slow);
    fake.on("PUT", SITE, BOARD, asking_for("8"));
    let client = client(&fake);
    let start = tokio::time::Instant::now();

    let change = json!({});
    let (read, refused) = tokio::join!(
        client.get::<Named>(STORY, &[]),
        client.send(Method::PUT, BOARD, &change)
    );
    let answered = start.elapsed().as_secs();
    let next = client.get::<Named>(STORY, &[]).await;

    assert!(read.is_ok() && refused.is_err() && next.is_ok());
    assert_eq!(answered, 1);
    let seen = fake.seen();
    assert_eq!(seen.len(), 3);
    let sent = (seen[2].at - start).as_secs_f64();
    assert!((8.0..9.01).contains(&sent), "{sent}");
}

/// Three requests come back one by one, each with a new pause.
#[tokio::test(start_paused = true)]
async fn new_pauses_do_not_keep_a_request_waiting_for_ever() {
    let fake = Fake::start();
    let paths = [(1, "/rest/a"), (8, "/rest/b"), (14, "/rest/c")];
    for (seconds, path) in paths {
        let slow = asking_for("9").after(Duration::from_secs(seconds));
        fake.on("GET", SITE, path, slow);
    }
    let client = client(&fake);
    let start = tokio::time::Instant::now();

    let last = async {
        tokio::time::sleep(Duration::from_secs(2)).await;
        let result = client.get::<Named>(STORY, &[]).await;
        (result, start.elapsed().as_secs())
    };
    let others = async {
        let [a, b, c] = paths.map(|(_, path)| client.get::<Named>(path, &[]));
        tokio::join!(a, b, c)
    };
    let ((result, ended), _) = tokio::join!(last, others);

    assert!(matches!(result, Err(PortError::Busy { .. })), "{result:?}");
    assert_eq!(ended, 2 + 15);
    assert!(fake.seen().iter().all(|seen| seen.url.path() != STORY));
}

/// Jira asked for nothing, so it isn't called busy.
#[tokio::test(start_paused = true)]
async fn our_own_line_is_no_limit_of_jira() {
    let fake = Fake::start();
    let slow = named("Alex").after(Duration::from_secs(19));
    fake.on("GET", SITE, STORY, slow);
    let client = client(&fake);
    let get = || client.get::<Named>(STORY, &[]);

    let (last, ..) = tokio::join!(
        async {
            tokio::time::sleep(Duration::from_millis(10)).await;
            get().await
        },
        get(),
        get(),
        get(),
        get()
    );

    let error = last.expect_err("should wait too long");
    assert!(matches!(error, PortError::NotSent(_)), "{error:?}");
    assert!(error.to_string().contains("cruisectl is still waiting"));
}

#[tokio::test(start_paused = true)]
async fn a_pause_counts_for_all_requests() {
    let fake = Fake::start();
    fake.on("GET", SITE, BOARD, asking_for("5"));
    fake.on("GET", SITE, BOARD, named("Board"));
    fake.on("GET", SITE, STORY, named("Alex"));
    fake.on("PUT", SITE, STORY, Reply::text(204, ""));
    let client = client(&fake);
    let start = tokio::time::Instant::now();

    let first = client.get::<Named>(BOARD, &[]);
    let later = async {
        tokio::time::sleep(Duration::from_secs(1)).await;
        let change = json!({});
        tokio::join!(
            client.get::<Named>(STORY, &[]),
            client.send(Method::PUT, STORY, &change)
        )
    };
    let (first, (read, written)) = tokio::join!(first, later);

    assert!(first.is_ok() && read.is_ok() && written.is_ok());
    let times = fake
        .seen()
        .into_iter()
        .map(|seen| (seen.at - start).as_secs_f64());
    let times: Vec<f64> = times.collect();
    assert_eq!(times.len(), 4);
    assert!(
        times[1..].iter().all(|time| (5.0..6.01).contains(time)),
        "{times:?}"
    );
}

/// Waiting for it would look like a hanging program.
#[tokio::test(start_paused = true)]
async fn during_a_long_pause_nothing_is_sent() {
    let fake = Fake::start();
    fake.on("GET", SITE, BOARD, asking_for("90"));
    let client = client(&fake);

    let first = client.get::<Named>(BOARD, &[]).await.expect_err("busy");
    let read = client.get::<Named>(STORY, &[]).await.expect_err("busy");
    let written = client.send(Method::PUT, STORY, &json!({})).await;

    for error in [first, read, written.expect_err("busy")] {
        assert!((88..=91).contains(&busy_seconds(&error)), "{error:?}");
    }
    assert_eq!(fake.seen().len(), 1);
}

/// Jira counts the changes of each story, so the others may go on.
#[tokio::test(start_paused = true)]
async fn the_limit_of_one_story_stops_no_other() {
    let fake = Fake::start();
    let limit = asking_for("90").header("RateLimit-Reason", "jira-per-issue-on-write");
    fake.on("PUT", SITE, STORY, limit);
    fake.on("GET", SITE, BOARD, named("Board"));
    let client = client(&fake);

    let written = client.send(Method::PUT, STORY, &json!({})).await;
    let read = client.get::<Named>(BOARD, &[]).await;

    assert!(matches!(written, Err(PortError::Busy { .. })));
    assert!(read.is_ok(), "{read:?}");
}

#[tokio::test(start_paused = true)]
async fn without_advice_the_pauses_double_until_the_fourth_try() {
    let (result, fake) = read(STORY, vec![busy(429)]).await;

    let seconds = busy_seconds(&result.expect_err("should fail"));
    assert!((15..=17).contains(&seconds), "{seconds}");
    let pauses = pauses(&fake);
    assert_eq!(pauses.len(), 3, "{pauses:?}");
    for (pause, planned) in pauses.iter().zip([2.0, 4.0, 8.0]) {
        // A little more, because timers count whole milliseconds.
        let range = planned * 0.7..=planned * 1.3 + 0.01;
        assert!(range.contains(pause), "{pauses:?}");
    }
}

#[test]
fn pauses_vary() {
    let pause = || match next(1, None) {
        Next::TryAfter(pause) => pause,
        Next::GiveUpFor(pause) => panic!("gives up for {pause:?}"),
    };
    let all: Vec<Duration> = (0..100).map(|_| pause()).collect();

    let (shortest, longest) = (all.iter().min(), all.iter().max());

    assert!(
        shortest < Some(&Duration::from_millis(1_800)),
        "{shortest:?}"
    );
    assert!(longest > Some(&Duration::from_millis(2_200)), "{longest:?}");
}

#[test]
fn no_pause_is_longer_than_half_a_minute() {
    assert_eq!(next(9, None), Next::GiveUpFor(Duration::from_secs(30)));
}
