//! Logs, which lie on another host.

use super::*;
use crate::github::fake::STORAGE;
use crate::github::log_lines;
use crate::github::logs::{LogPart, address};

const LOG: [&str; 7] = ["repos", "shop", "pay", "actions", "jobs", "9", "logs"];
const LOG_PATH: &str = "/repos/shop/pay/actions/jobs/9/logs";

async fn job(storage: Reply) -> (Fake, Client) {
    let (fake, client) = start(alex()).await;
    let there = format!("http://{STORAGE}/job/9?sig=x%2Fy");
    let moved = Reply::text(302, "").header("Location", &there);
    fake.on("GET", API, LOG_PATH, moved);
    fake.on("GET", STORAGE, "/job/9", storage);
    (fake, client)
}

fn part(status: u16, bytes: &str, range: &str) -> Reply {
    Reply::text(status, bytes).header("Content-Range", range)
}

fn log_part(bytes: &str, size: u64, is_whole: bool) -> LogPart {
    LogPart {
        bytes: bytes.into(),
        size,
        is_whole,
    }
}

#[tokio::test(start_paused = true)]
async fn the_login_never_reaches_the_log_host() {
    let (fake, client) = job(Reply::text(200, "Hello")).await;

    let log = client.log(&LOG, None).await.expect("a log");

    assert_eq!(log, log_part("Hello", 5, true));
    let seen = asked(&fake);
    assert_eq!(seen.len(), 2);
    assert!(seen[0].bearer().is_some());
    let there = format!("http://{STORAGE}/job/9?sig=x%2Fy");
    assert_eq!(seen[1].url.to_string(), there);
    assert!(!seen[1].headers.contains_key("authorization"));
    let said = format!("{:?}", seen[1]);
    assert!(!said.contains("made-up"));
}

#[test]
fn a_log_comes_only_from_a_safe_address() {
    let of = |text: &str| address(text, "https", API).is_some();

    assert!(of("https://results.blob.core.windows.net/x/y?sig=a%2Bb"));
    for bad in [
        "http://results.example.net/x",
        "ftp://results.example.net/x",
        "file:///etc/hostname",
        "https://127.0.0.1/x",
        "https://2130706433/x",
        "https://0x7f.1/x",
        "https://[::1]/x",
        "https://localhost/x",
        "https://LOCALHOST./x",
        "https://a.localhost/x",
        "https://router/x",
        "https://printer.local/x",
        "https://wiki.internal/x",
        "https://nas.home.arpa/x",
        "https://nas.lan/x",
        "https://someone@results.example.net/x",
        "https://results.example.net:8443/x",
        // A repo that moved, and no log.
        "https://api.github.com/repositories/9/actions/jobs/9/logs",
        "/x",
        "",
    ] {
        assert!(!of(bad), "{bad}");
    }
}

#[tokio::test(start_paused = true)]
async fn an_unsafe_address_is_not_asked() {
    for there in ["http://localhost/job/9", "https://logs.example.net/x"] {
        let (fake, client) = start(alex()).await;
        let moved = Reply::text(302, "").header("Location", there);
        fake.on("GET", API, LOG_PATH, moved);

        let log = client.log(&LOG, None).await;

        assert!(matches!(log, Err(Failed::Unreadable(_))), "{log:?}");
        assert_eq!(asked(&fake).len(), 1);
    }
}

#[tokio::test(start_paused = true)]
async fn a_part_of_a_log_knows_the_whole_size() {
    let (fake, client) = job(part(206, "cde", "bytes 2-4/900")).await;
    let log = client.log(&LOG, Some(2..5)).await.expect("a part");
    assert_eq!(log, log_part("cde", 900, false));
    let headers = &asked(&fake)[1].headers;
    assert_eq!(headers["range"], "bytes=2-4");
    // Packed bytes would be counted in another way.
    assert_eq!(headers["accept-encoding"], "identity");

    // Some hosts send everything, which shouldn't be asked for once more.
    let (_fake, client) = job(Reply::text(200, "abcdefgh")).await;
    let log = client.log(&LOG, Some(2..5)).await.expect("a part");
    assert_eq!(log, log_part("abcdefgh", 8, true));

    // There is nothing after the end.
    let (_fake, client) = job(part(416, "", "bytes */900")).await;
    let log = client.log(&LOG, Some(900..950)).await.expect("a part");
    assert_eq!(log, log_part("", 900, false));
}

#[tokio::test(start_paused = true)]
async fn another_part_than_asked_for_is_refused() {
    for odd in ["bytes 0-2/900", "bytes 2-4/*", "x", "bytes 2-9/900"] {
        let (_fake, client) = job(part(206, "abc", odd)).await;
        let log = client.log(&LOG, Some(2..5)).await;
        assert!(matches!(log, Err(Failed::Unreadable(_))), "{odd}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_log_that_is_not_there_yet_or_any_more_is_not_found() {
    for status in [404, 410] {
        let (_fake, client) = job(Reply::text(status, "<Error/>")).await;
        let log = client.log(&LOG, None).await;
        assert_eq!(log, Err(Failed::NotFound));
    }
}

/// That way leaves out addresses in the network of the user.
#[tokio::test(start_paused = true)]
async fn a_log_comes_over_the_way_for_addresses_of_others() {
    let (inside, outside) = (Fake::start(), Fake::start());
    inside.hold(alex());
    let there = format!("http://{STORAGE}/job/9");
    let moved = Reply::text(302, "").header("Location", &there);
    inside.on("GET", API, LOG_PATH, moved);
    outside.on("GET", STORAGE, "/job/9", Reply::text(200, "Hello"));
    let webs = Webs {
        api: Web::unpacking_to_fake(&inside),
        outside: Web::unpacking_to_fake(&outside),
        clock: up,
        hidden: Hidden::default(),
    };
    let own = Token::Own(Secret::new(MINE));
    let connected = connect_over(webs, &no_gh(), "github.com", own).await;

    let log = connected.expect("a client").client.log(&LOG, None).await;

    assert_eq!(log.expect("a log").bytes, b"Hello");
}

/// Its answer must not be able to end the engine.
#[tokio::test(start_paused = true)]
async fn an_empty_part_is_refused() {
    for range in [0..5, 2..5] {
        let odd = format!("bytes {}-{}/900", range.start, range.start);
        let (_fake, client) = job(part(206, "", &odd)).await;
        let log = client.log(&LOG, Some(range)).await;
        assert!(matches!(log, Err(Failed::Unreadable(_))), "{log:?}");
    }
}

/// What the storage says concerns neither the login nor GitHub's limits.
#[tokio::test(start_paused = true)]
async fn a_problem_of_the_log_host_stops_nothing() {
    for status in [401, 403, 429, 500] {
        let (fake, client) = job(Reply::text(status, "").header("Retry-After", "600")).await;
        fake.on("GET", API, PAY, pay());

        let log = client.log(&LOG, None).await;

        assert!(matches!(log, Err(Failed::NoAnswer(_))), "{log:?}");
        assert!(read(&client).await.is_ok());
    }
}

#[tokio::test(start_paused = true)]
async fn escape_codes_in_a_log_do_not_get_through() {
    let text = "2026-12-22T19:51:43.6841990Z \u{1b}[31mred\u{1b}[0m \u{1b}]0;x\u{7}end\n";
    let (_fake, client) = job(Reply::text(200, text)).await;

    let log = client.log(&LOG, None).await.expect("a log");

    assert_eq!(log.bytes, text.as_bytes(), "the client changes nothing");
    let lines = format!("{:?}", log_lines(&log.bytes));
    assert!(lines.contains("red") && lines.contains("end"), "{lines}");
    assert!(
        !lines.contains("u{1b}") && !lines.contains("[31m"),
        "{lines}"
    );
}
