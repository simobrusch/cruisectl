//! The login stays out of everything that people can see.

use reqwest::Method;

use super::*;
use crate::http::fake::log_of;

const QUERY: &str = "query Who { viewer { login } }";

fn odd(status: u16, text: &str) -> Reply {
    let body = json!({
        "message": text,
        "errors": [{"message": text, "field": text, "type": "FORBIDDEN", "path": [text]}],
    });
    Reply::json(status, &body)
        .header("Deprecation", text)
        .header("Sunset", text)
        .header("Retry-After", text)
        .header("Location", &format!("http://elsewhere.example.com/{MINE}"))
        .header(
            "Link",
            &format!("<http://x.example.com/{MINE}>; rel=\"next\""),
        )
        .header("X-Accepted-GitHub-Permissions", text)
        .header("X-GitHub-SSO", &format!("required; url=https://x/{text}"))
}

/// Everything that a client can do, against a server that repeats the login.
async fn failures(reply: Reply) -> Vec<Failed> {
    let (fake, client) = start(alex().query("Who", reply.clone())).await;
    fake.on("GET", API, PAY, reply.clone());
    fake.on("PUT", API, PAY, reply);
    let read = client.get::<Named>(&REPO, &[]).await.err();
    let pages = client.pages::<Named>(&REPO, &[], 9).await.err();
    let log = client.log(&REPO, None).await.err();
    let asked = client.ask::<Option<Named>>(QUERY, json!({})).await;
    let (asked, denied) = match asked {
        Ok(found) => (None, found.split().1),
        Err(error) => (Some(error), None),
    };
    let sent = client.send(ALEX, Method::PUT, &REPO, &json!({})).await;
    let shown = format!("{client:?} {denied:?}");
    let failures = [read, pages, log, asked, sent.err()].into_iter().flatten();
    failures.chain([Failed::Refused(shown)]).collect()
}

#[tokio::test(start_paused = true)]
async fn no_token_is_in_any_error_or_log() {
    // The second one only becomes the token once it is cleaned, and the third one
    // is where a long text is cut.
    let hidden = MINE.replace("up", "u\u{200b}p");
    let far = format!("{}{MINE}", "x".repeat(290));
    let said = format!("Bearer {MINE} {hidden}");
    let mut shown = Vec::new();

    let log = log_of(async {
        for text in [&said, &far] {
            for status in [
                200, 301, 302, 400, 401, 403, 404, 409, 410, 422, 429, 500, 503,
            ] {
                let failures = failures(odd(status, text)).await;
                shown.extend(failures.iter().map(|x| format!("{x}\n{x:?}")));
            }
        }
    })
    .await;

    let shown = shown.join("\n");
    assert!(shown.contains("***") && log.contains("***"));
    for (place, text) in [("an error", shown), ("the log", log)] {
        let parts = [MINE, "made-up", "shop"];
        let found = parts.iter().position(|part| text.contains(part));
        assert_eq!(found, None, "in {place}");
    }
}

/// The log only has the words of GitHub itself.
#[tokio::test(start_paused = true)]
async fn no_name_is_in_a_note_about_an_old_address() {
    let old = Reply::json(200, &json!({})).header("Deprecation", "true");
    let log = log_of(async {
        for path in [
            "orgs/zebra/teams/zebra/members/zebra",
            "repos/zebra/zebra/environments/zebra",
            "repos/zebra/zebra/collaborators/zebra/permission",
            "repos/zebra/zebra/labels/zebra",
            "repos/actions/labels/contents/zebra/issues",
            "repos/zebra/zebra/git/ref/heads/pulls",
            "repos/zebra/zebra/zebra/9",
            "users/issues/repos",
            "notifications/threads/9",
        ] {
            let (fake, client) = start(alex()).await;
            fake.on("GET", API, &format!("/{path}"), old.clone());
            let parts: Vec<_> = path.split('/').collect();
            let answer = client.get::<serde_json::Value>(&parts, &[]).await;
            assert!(answer.is_ok(), "{answer:?}");
        }
    })
    .await;

    let notes: Vec<_> = log
        .lines()
        .filter_map(|x| x.split_once("will remove GET "))
        .collect();
    let paths: Vec<_> = notes
        .iter()
        .filter_map(|(_, x)| x.split(':').next())
        .collect();
    assert_eq!(
        paths,
        [
            "/orgs/*/teams/*/members/*",
            "/repos/*/*/environments/*",
            "/repos/*/*/collaborators/*/permission",
            "/repos/*/*/labels/*",
            "/repos/*/*/contents/*/*",
            "/repos/*/*/git/*/*/*",
            "/repos/*/*/*/*",
            "/users/*/repos",
            "/notifications/threads/*",
        ]
    );
}

#[test]
fn a_token_does_not_show_itself() {
    let gh = Token::Gh {
        host: "github.com".into(),
        user: None,
    };
    let shown = format!("{:?} {gh:?}", Token::Own(Secret::new(MINE)));
    assert!(shown.contains("***") && !shown.contains("made-up"));
}
