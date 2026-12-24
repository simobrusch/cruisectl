//! Nothing takes longer than somebody wants to wait, and the error says what took
//! so long.

use std::fs;
use std::time::Duration;

use reqwest::Method;
use tokio::time::Instant;

use super::gh::Script;
use super::*;
use crate::github::client::is_over;

const OTHER: [&str; 3] = ["repos", "shop", "cart"];
const OTHER_PATH: &str = "/repos/shop/cart";
const OLD: &str = "gho_made-up-old";

/// GitHub has a problem, and takes its time to say so.
fn slow_trouble() -> Reply {
    Reply::text(503, "").after(Duration::from_secs(19))
}

fn slow() -> Reply {
    pay().after(Duration::from_secs(19))
}

async fn change(client: &Client) -> Failed {
    let sent = client.send(ALEX, Method::PUT, &OTHER, &json!({})).await;
    sent.expect_err("should fail")
}

#[tokio::test(start_paused = true)]
async fn a_read_ends_while_somebody_still_waits_for_it() {
    for (is_users, longest) in [(true, 30), (false, 90)] {
        let (fake, client) = start(alex().query("Who", slow_trouble())).await;
        fake.on("GET", API, PAY, slow_trouble());
        let client = if is_users { client.for_user() } else { client };

        let begin = Instant::now();
        let read = read(&client).await;
        let took = begin.elapsed().as_secs();
        assert!(read.is_err() && took <= longest, "{took} s");

        let begin = Instant::now();
        let query = "query Who($first: Int!) { name }";
        let answer = client.ask::<Named>(query, json!({"first": 10})).await;
        let took = begin.elapsed().as_secs();
        assert!(answer.is_err() && took <= longest, "{took} s");
    }
}

#[tokio::test(start_paused = true)]
async fn the_second_half_of_a_question_has_no_time_of_its_own() {
    let gives_up = Reply::text(502, "").after(Duration::from_secs(16));
    let (fake, client) = start(alex().query("Who", gives_up)).await;
    let begin = Instant::now();

    let query = "query Who($first: Int!) { name }";
    let variables = json!({"first": 10});
    let answer = client.for_user().ask::<Named>(query, variables).await;

    assert!(matches!(answer, Err(Failed::NoAnswer(_))), "{answer:?}");
    assert!(begin.elapsed() <= Duration::from_millis(30_100));
    assert_eq!(asked(&fake).len(), 2);
}

/// Reads a list whose second page has this answer.
async fn list(second: Reply) -> Result<Found<Vec<Named>>, Failed> {
    let (fake, client) = start(alex()).await;
    let next = format!("<http://{API}{OTHER_PATH}>; rel=\"next\"");
    let first = Reply::json(200, &json!([{"name": "pay"}])).header("Link", &next);
    fake.on("GET", API, PAY, first);
    fake.on("GET", API, OTHER_PATH, second);
    client.for_user().pages(&REPO, &[], 100).await
}

#[tokio::test(start_paused = true)]
async fn what_was_read_until_the_end_is_not_lost() {
    // The second one gives up before the end of the whole list.
    for second in [slow_trouble(), pay().after(Duration::from_secs(60))] {
        let items = list(second).await;

        let (items, missing) = items.expect("the first page").split();
        assert_eq!((items.len(), missing), (1, Some(Missing::Items)));
    }
}

#[tokio::test(start_paused = true)]
async fn a_first_page_without_an_answer_is_an_error() {
    let (_fake, client) = repo(vec![pay().after(Duration::from_secs(60))]).await;

    let items = client.for_user().pages::<Named>(&REPO, &[], 100).await;

    assert!(matches!(items, Err(Failed::NoAnswer(_))), "{items:?}");
}

#[tokio::test(start_paused = true)]
async fn a_refusal_of_a_later_page_keeps_its_meaning() {
    let missing = list(Reply::says(404, "Not Found")).await;
    let right = list(Reply::says(403, "No.")).await;
    let login = list(Reply::says(401, "Bad credentials")).await;

    assert_eq!(missing, Err(Failed::NotFound));
    assert!(matches!(right, Err(Failed::MissingRight { .. })));
    assert!(matches!(login, Err(Failed::Login(_))));
}

/// Such an answer can also come in the last moment.
#[tokio::test]
async fn only_missing_time_cuts_a_list() {
    let now = Instant::now();
    let text = || String::from("No.");
    let right = Failed::MissingRight { needs: text() };
    for error in [Failed::Login(text()), right, Failed::Refused(text())] {
        assert!(!is_over(&error, now), "{error:?}");
    }
    assert!(is_over(&Failed::NoAnswer(text()), now));
    let later = now + Duration::from_secs(9);
    assert!(!is_over(&Failed::NoAnswer(text()), later));
}

#[tokio::test(start_paused = true)]
async fn our_own_line_is_no_problem_of_github() {
    let (fake, client) = repo(vec![slow()]).await;
    let (first, second, third) = tokio::join!(read(&client), read(&client), read(&client));

    assert!(first.is_ok() && second.is_ok());
    let error = third.expect_err("should wait too long");
    assert!(matches!(error, Failed::NotSent(_)), "{error:?}");
    assert!(error.to_string().contains("cruisectl is still waiting"));
    assert_eq!(asked(&fake).len(), 2);

    // A change waits for the change before it, or for what the user reads.
    fake.on("PUT", API, OTHER_PATH, slow());
    let (_, second) = tokio::join!(change(&client), change(&client));
    let mine = client.for_user();
    let behind = async {
        tokio::time::sleep(Duration::from_secs(1)).await;
        change(&client).await
    };
    let (_, third) = tokio::join!(read(&mine), behind);
    for error in [second, third] {
        assert!(matches!(error, Failed::NotSent(_)), "{error:?}");
        assert!(error.to_string().contains("cruisectl is still waiting"));
    }
    assert_eq!(asked(&fake).len(), 4);
}

/// The caller would have to say that nobody knows what happened if it gave up
/// first, so we have to be first.
#[tokio::test(start_paused = true)]
async fn a_change_ends_before_its_caller_gives_up() {
    let (fake, client) = start(alex()).await;
    fake.on("PUT", API, OTHER_PATH, slow());
    let begin = Instant::now();

    let error = change(&client).await;

    assert!(matches!(error, Failed::NoAnswer(_)), "{error:?}");
    let took = begin.elapsed();
    assert!(took < Duration::from_millis(18_500), "{took:?}");
}

/// A first login, and then a `gh` that waits until there is a file.
#[tokio::test]
async fn waiting_for_gh_is_no_problem_of_github() {
    let script = Script::new(&format!(
        "echo x >> calls
         [ $(wc -l < calls) = 1 ] && echo {OLD} && exit
         while [ ! -e go ] && [ -e gh ]; do sleep 0.02; done"
    ));
    let fake = Fake::start();
    fake.hold(Data::default().person(OLD, 101, "alex"));
    let token = Token::Gh {
        host: "github.com".into(),
        user: None,
    };
    let connected = connect_over(web(&fake), &script.gh(), "github.com", token).await;
    let client = connected.expect("a client").client;
    fake.edit(|github| github.expire(OLD));
    // From here on, only `gh` takes real time, and it doesn't end.
    tokio::time::pause();

    let begin = Instant::now();
    let mine = client.for_user();
    let errors = [
        change(&client).await,
        read(&mine).await.expect_err("no login"),
    ];

    fs::write(script.path("go"), "").expect("should write");
    assert!(begin.elapsed() < Duration::from_secs(18 + 31));
    assert!(matches!(errors[0], Failed::NotSent(_)), "{errors:?}");
    assert!(matches!(errors[1], Failed::NoAnswer(_)), "{errors:?}");
    for error in errors.map(|error| error.to_string()) {
        assert!(
            error.contains("gh ") && error.contains("keyring"),
            "{error}"
        );
        assert!(!error.contains("GitHub"), "{error}");
    }
}
