//! What every service can rely on.

use std::time::Duration;

use reqwest::header::{AUTHORIZATION, HeaderMap, HeaderValue, RETRY_AFTER};
use reqwest::{Method, Request, Url};

use super::address::address;
use super::fake::{Fake, Reply, Seen, Service};
use super::login::Login;
use super::outdated::Outdated;
use super::turns::Turns;
use super::wait::{Next, asked, next};
use super::web::Web;
use crate::ports::PortError;
use crate::secrets::Secret;

const HOST: &str = "api.example.com";
const TOKEN: &str = "made-up-token";

/// A service without any data.
struct Nobody;

impl Service for Nobody {
    fn answer(&mut self, _: &Seen) -> Option<Reply> {
        None
    }

    fn missing(route: &str) -> Reply {
        Reply::text(404, route)
    }
}

fn base() -> Url {
    format!("http://{HOST}").parse().expect("an address")
}

fn login() -> Login {
    Login::new(&base(), &format!("Bearer {TOKEN}")).expect("a login")
}

fn get(url: &str) -> Request {
    Request::new(Method::GET, url.parse().expect("an address"))
}

fn at(parts: &[&str]) -> Option<String> {
    address(&base(), parts, &[]).map(|url| url.path().to_string())
}

/// Sends a request with a login to a server that has this answer.
async fn sent(reply: Reply) -> (super::web::Reply, Vec<Seen>) {
    let fake = Fake::<Nobody>::start();
    fake.on("GET", HOST, "/repos", reply);
    let url = address(&base(), &["repos"], &[]).expect("an address");
    let request = Request::new(Method::GET, url);
    let reply = Web::to_fake(&fake).send_as(&login(), request).await;
    let Ok(reply) = reply else {
        panic!("should get an answer");
    };
    (reply, fake.seen())
}

#[test]
fn a_part_with_a_slash_stays_one_part() {
    let branch = at(&["repos", "shop", "pay", "branches", "feat/x"]);
    assert_eq!(branch.as_deref(), Some("/repos/shop/pay/branches/feat%2Fx"));
    // Neither can a part be mistaken for one that is already encoded.
    assert_eq!(at(&["feat%2Fx"]).as_deref(), Some("/feat%252Fx"));
    assert_eq!(at(&["a?b#c"]).as_deref(), Some("/a%3Fb%23c"));
}

#[test]
fn dots_are_no_part() {
    for odd in ["", ".", "..", "%2e", ".%2E", ".\t.", "a\\b", "a\nb"] {
        assert_eq!(at(&["repos", odd, "pay"]), None, "{odd:?}");
    }
    assert_eq!(at(&["repos", "..", ".."]), None);
    // These only contain dots.
    assert_eq!(at(&["v1.2", "..x"]).as_deref(), Some("/v1.2/..x"));
    assert_eq!(at(&["../x"]).as_deref(), Some("/..%2Fx"));
}

#[test]
fn a_longest_pause_is_up_to_the_service() {
    let mut headers = HeaderMap::new();
    headers.insert(RETRY_AFTER, HeaderValue::from_static("7200"));
    let minutes = |count: u64| Duration::from_secs(count * 60);

    for longest in [minutes(5), minutes(60)] {
        assert_eq!(asked(&headers, longest), Some(longest));
    }
    assert_eq!(asked(&headers, minutes(180)), Some(minutes(120)));
}

#[tokio::test(start_paused = true)]
async fn a_redirect_is_an_answer_and_not_followed() {
    let there = "http://elsewhere.example.com/";

    let (reply, seen) = sent(Reply::text(302, "").header("Location", there)).await;

    assert_eq!(reply.status, 302);
    assert_eq!(reply.headers["location"], there);
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].url.host_str(), Some(HOST));
}

#[tokio::test(start_paused = true)]
async fn a_note_about_an_old_address_hides_the_login_of_any_service() {
    let old = Reply::text(200, "")
        .header("Deprecation", &format!("Bearer {TOKEN}"))
        .header("Sunset", &TOKEN.replace("up", "u\u{200b}p"));
    let (reply, _) = sent(old).await;
    let secrets = [Secret::new(TOKEN)];
    let outdated = Outdated::default();
    let note = || outdated.note("GitHub", &Method::GET, "/repos", &reply, &secrets);

    let text = note().expect("a note");

    assert_eq!(
        text,
        "GitHub will remove GET /repos: deprecated Bearer ***, end ***"
    );
    assert_eq!(note(), None, "once is enough");
}

#[test]
fn a_login_is_only_for_its_own_scheme_host_and_port() {
    let carries = |url: &str| {
        let mut request = get(url);
        Login::put(Some(&login()), &mut request);
        request.headers().contains_key(AUTHORIZATION)
    };

    for own in ["http://api.example.com/x", "http://API.example.com:80"] {
        assert!(carries(own), "{own}");
    }
    for foreign in [
        "https://api.example.com/x",
        "http://api.example.com:8080/x",
        "http://example.com/x",
        "http://logs.api.example.com/x",
        "http://api.example.com.example.net/x",
        "http://api.example.com@example.net/x",
    ] {
        assert!(!carries(foreign), "{foreign}");
    }
}

#[tokio::test(start_paused = true)]
async fn another_host_or_port_never_sees_a_login() {
    let fake = Fake::<Nobody>::start();
    let web = Web::to_fake(&fake);
    let by_hand = |url: &str| {
        let mut request = get(url);
        let value = HeaderValue::from_static("Bearer made-up-token");
        request.headers_mut().insert(AUTHORIZATION, value);
        request
    };
    let [home, port, host] = ["", ":8080", ".example.net"].map(|x| format!("http://{HOST}{x}/"));

    for url in [&port, &host] {
        let sent = web.send_as(&login(), by_hand(url)).await;
        assert!(sent.is_ok(), "{url}");
    }
    // Only a `Login` can say where it may go.
    assert!(web.send(by_hand(&home)).await.is_ok());
    assert!(web.send_as(&login(), get(&home)).await.is_ok());

    let seen = fake.seen();
    let logins = seen.iter().map(|x| x.headers.get("authorization"));
    let expected = format!("Bearer {TOKEN}");
    assert_eq!(
        logins.collect::<Vec<_>>(),
        [None, None, None, Some(&expected)]
    );
}

#[test]
fn a_request_does_not_show_its_login() {
    let mut request = get("http://api.example.com/x");

    Login::put(Some(&login()), &mut request);

    let shown = format!("{request:?} {request:#?}");
    assert!(shown.contains("authorization"), "{shown}");
    assert!(!shown.contains(TOKEN), "{shown}");
}

#[test]
fn a_pause_that_nobody_asked_for_is_up_to_the_service() {
    let minute = Duration::from_secs(60);
    let second = Duration::from_secs(1);

    assert_eq!(next(1, None, minute), Next::GiveUpFor(minute));
    assert!(matches!(next(1, None, second), Next::TryAfter(_)));
    assert_eq!(next(1, Some(minute), second), Next::GiveUpFor(minute));
}

#[tokio::test(start_paused = true)]
async fn how_long_a_turn_is_waited_for_is_up_to_the_service() {
    let seconds = Duration::from_secs;
    for (patience, is_enough) in [(15, false), (60, true)] {
        let turns = Turns::new(1, seconds(patience));
        let slow = async {
            let _turn = turns.next().await.expect("a turn");
            tokio::time::sleep(seconds(27)).await;
        };

        let ((), waited) = tokio::join!(slow, turns.next());

        assert_eq!(waited.is_ok(), is_enough, "{patience}");
        if let Err(error) = waited {
            assert!(matches!(error, PortError::Busy { .. }), "{error:?}");
        }
    }
}
