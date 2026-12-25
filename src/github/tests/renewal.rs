//! Several requests with a login that changes under their feet.

use std::fs;
use std::time::Duration;

use tokio::time::{Instant, sleep};

use super::gh::Script;
use super::login::{NEW, OLD, by_gh, connect, expired};
use super::*;

const NEWER: &str = "gho_made-up-newer";
const OTHER: [&str; 3] = ["repos", "shop", "cart"];
const OTHER_PATH: &str = "/repos/shop/cart";
/// Long enough for another request to get a new login.
const LATE: Duration = Duration::from_millis(1500);

fn wrong() -> Reply {
    Reply::says(401, "Bad credentials")
}

/// All three logins are Alex's, and good as long as no answer says otherwise.
async fn alex_at(script: &Script) -> (Fake, Client) {
    let fake = Fake::start();
    let data = Data::default().person(OLD, 101, "alex");
    fake.hold(data.person(NEW, 101, "alex").person(NEWER, 101, "alex"));
    let connected = connect(&fake, &script.gh(), by_gh(None)).await;
    (fake, connected.expect("a client").client)
}

async fn read_other(client: &Client) -> Result<Named, Failed> {
    let found = client.get::<Named>(&OTHER, &[]).await?;
    Ok(whole(found.into_inner().as_ref().clone()))
}

fn with(fake: &Fake, login: &str) -> usize {
    let seen = asked(fake);
    seen.iter().filter(|x| x.bearer() == Some(login)).count()
}

#[tokio::test]
async fn a_new_login_that_is_refused_too_ends_it() {
    let script = Script::with_lines(&[OLD, NEW]);
    let (fake, client) = alex_at(&script).await;
    fake.on("GET", API, PAY, wrong());

    for _ in 0..3 {
        let error = read(&client).await.expect_err("should fail");
        assert!(matches!(error, Failed::Login(_)), "{error:?}");
    }

    assert_eq!((with(&fake, OLD), with(&fake, NEW)), (1, 1));
    assert_eq!(script.calls().len(), 2);
}

#[tokio::test]
async fn a_late_refusal_of_the_old_login_says_nothing_about_the_new_one() {
    let script = Script::with_lines(&[OLD, NEW]);
    let (fake, client) = alex_at(&script).await;
    fake.on("GET", API, PAY, wrong().after(LATE));
    fake.on("GET", API, PAY, pay());
    fake.on("GET", API, OTHER_PATH, wrong());
    fake.on("GET", API, OTHER_PATH, pay());

    let mine = client.for_user();
    let (late, quick) = tokio::join!(read(&client), read_other(&mine));

    assert!(late.is_ok() && quick.is_ok(), "{late:?} {quick:?}");
    assert_eq!(
        script.calls().len(),
        2,
        "at the start and after the first 401"
    );
}

#[tokio::test]
async fn a_late_refusal_does_not_close_a_newer_login() {
    let script = Script::with_lines(&[OLD, NEW, NEWER]);
    let (fake, client) = alex_at(&script).await;
    for reply in [wrong(), wrong().after(LATE), pay()] {
        fake.on("GET", API, PAY, reply);
    }
    fake.on("GET", API, OTHER_PATH, wrong());
    fake.on("GET", API, OTHER_PATH, pay());

    let mine = client.for_user();
    let quick = async {
        while with(&fake, NEW) == 0 {
            sleep(Duration::from_millis(5)).await;
        }
        read_other(&mine).await
    };
    let (late, quick) = tokio::join!(read(&client), quick);

    assert!(quick.is_ok(), "{quick:?}");
    assert!(!matches!(late, Err(Failed::Login(_))), "{late:?}");
    assert!(read(&client).await.is_ok());
}

/// A refused login that is sent again and again gets the right one blocked.
#[tokio::test]
async fn another_try_asks_gh_before_github() {
    let script = Script::with_lines(&[OLD, OLD, NEW]);
    let new = Data::default().person(NEW, 101, "alex");
    let (fake, client) = expired(&script, new).await;
    assert!(matches!(read(&client).await, Err(Failed::Login(_))));

    client.try_login_again();

    assert!(read(&client).await.is_ok());
    assert_eq!(with(&fake, OLD), 1);
}

/// It may have been GitHub's mistake, and the user wants to know.
#[tokio::test]
async fn another_try_can_be_with_the_same_login() {
    let script = Script::with_lines(&[OLD]);
    let (fake, client) = expired(&script, Data::default()).await;
    assert!(matches!(read(&client).await, Err(Failed::Login(_))));

    client.try_login_again();
    assert!(matches!(read(&client).await, Err(Failed::Login(_))));
    fake.edit(|github| github.let_in(OLD, 101, "alex"));
    assert!(matches!(read(&client).await, Err(Failed::Login(_))));

    client.try_login_again();
    assert!(read(&client).await.is_ok());
}

/// `gh` fails until there is a file.
#[tokio::test]
async fn a_problem_of_gh_pauses_and_does_not_end_the_login() {
    for said in [
        "failed to read the keyring",
        "no oauth token found for github.com",
        "the token for github.com has expired",
    ] {
        let script = Script::new(&format!(
            "echo x >> calls
             [ $(wc -l < calls) = 1 ] && echo {OLD} && exit
             [ -e open ] && echo {NEW} && exit
             echo '{said}' >&2; exit 1"
        ));
        let new = Data::default().person(NEW, 101, "alex");
        let (fake, client) = expired(&script, new).await;

        for _ in 0..3 {
            let error = read(&client).await.expect_err("should fail");
            assert!(matches!(error, Failed::NoAnswer(_)), "{error:?}");
            assert!(error.to_string().contains("gh auth"), "{error}");
        }
        assert_eq!(script.calls().len(), 2, "it isn't asked all the time");

        fs::write(script.path("open"), "").expect("should write");
        // Only the clock jumps: nothing runs now.
        tokio::time::pause();
        tokio::time::advance(Duration::from_secs(61)).await;
        tokio::time::resume();
        let answer = read(&client).await;
        assert!(answer.is_ok(), "{answer:?}");
        assert_eq!(with(&fake, OLD), 1);
    }
}

/// The user has to know about it, and a list that is only cut wouldn't say it.
#[tokio::test]
async fn a_problem_of_gh_is_told_on_a_later_page_too() {
    let script = Script::new(&format!(
        "echo x >> calls; [ $(wc -l < calls) = 1 ] && echo {OLD} && exit; exit 1"
    ));
    let (fake, client) = alex_at(&script).await;
    let next = format!("<http://{API}{OTHER_PATH}>; rel=\"next\"");
    let first = Reply::json(200, &json!([{"name": "pay"}])).header("Link", &next);
    fake.on("GET", API, PAY, first);
    fake.on("GET", API, OTHER_PATH, wrong());

    let items = client.pages::<Named>(&REPO, &[], 100).await;

    let error = items.expect_err("should fail");
    assert!(error.to_string().contains("gh auth"), "{error}");
}

/// The user doesn't have to wait for the end of the pause.
#[tokio::test]
async fn another_try_ends_the_pause_after_a_problem_of_gh() {
    let script = Script::new(&format!(
        "echo x >> calls
         case $(wc -l < calls) in
         1) echo {OLD};; 2) exit 1;; *) echo {NEW};;
         esac"
    ));
    let new = Data::default().person(NEW, 101, "alex");
    let (_fake, client) = expired(&script, new).await;
    assert!(matches!(read(&client).await, Err(Failed::NoAnswer(_))));

    client.try_login_again();

    assert!(read(&client).await.is_ok());
}

/// Between two changes is a second, so the first moment is over by then.
#[tokio::test]
async fn a_change_that_is_right_only_for_a_moment_goes_out_again_only_within_it() {
    for (moment, times) in [
        (Duration::from_millis(800), 1),
        (Duration::from_secs(60), 2),
    ] {
        let script = Script::with_lines(&[OLD, NEW]);
        let (fake, client) = alex_at(&script).await;
        fake.on("POST", API, PAY, wrong());
        fake.on("POST", API, PAY, Reply::json(200, &json!({})));
        let latest = Instant::now() + moment;

        let method = reqwest::Method::POST;
        let body = json!({});
        let sent = client.send_until(Some(latest), ALEX, method, &REPO, &body);
        let sent = sent.await;

        assert_eq!(asked(&fake).len(), times, "{sent:?}");
        assert_eq!(sent.is_ok(), times == 2, "{sent:?}");
        assert!(matches!(sent, Ok(_) | Err(Failed::NotSent(_))), "{sent:?}");
    }
}

/// Whoever sees the same answer with another login gets it again in full.
#[tokio::test]
async fn an_etag_belongs_to_the_login_too() {
    use crate::github::client::Fresh;

    let script = Script::with_lines(&[OLD, NEW]);
    let (fake, client) = alex_at(&script).await;
    fake.edit(|github| github.put(PAY, json!({"name": "pay"})));
    let is_same = async || {
        let answer = client.get::<Named>(&REPO, &[]).await.expect("a repo");
        matches!(answer, Fresh::Same(_))
    };

    assert_eq!((is_same().await, is_same().await), (false, true));
    fake.edit(|github| github.expire(OLD));
    assert_eq!((is_same().await, is_same().await), (false, true));
}

/// Otherwise no test would notice a request that lacks its login.
#[tokio::test(start_paused = true)]
async fn the_fake_wants_a_login_for_every_answer() {
    let (fake, client) = repo(vec![pay()]).await;
    fake.edit(|github| github.expire(MINE));

    assert!(matches!(read(&client).await, Err(Failed::Login(_))));
}
