//! What GitHub has, page by page.

use std::io::Write;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use flate2::Compression;
use flate2::write::GzEncoder;
use serde::Deserializer;

use super::*;
use crate::github::client::Fresh;

const FILES: [&str; 6] = ["repos", "shop", "pay", "pulls", "7", "files"];
const FILES_PATH: &str = "/repos/shop/pay/pulls/7/files";

fn names(names: &[&str]) -> serde_json::Value {
    names.iter().map(|name| json!({ "name": name })).collect()
}

fn list(items: &[&str]) -> Reply {
    Reply::json(200, &names(items))
}

fn with_next(reply: Reply, next: &str) -> Reply {
    let first = format!("<http://{API}{FILES_PATH}?page=1>; rel=\"first\"");
    reply.header("Link", &format!("{first}, <{next}>; rel=\"next\""))
}

fn packed(body: &[u8]) -> Reply {
    let mut packer = GzEncoder::new(Vec::new(), Compression::best());
    packer.write_all(body).expect("should pack");
    Reply::text(200, packer.finish().expect("should pack")).header("Content-Encoding", "gzip")
}

static PARSED: AtomicU32 = AtomicU32::new(0);

#[derive(Debug, PartialEq)]
struct Counted(String);

impl<'de> Deserialize<'de> for Counted {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        PARSED.fetch_add(1, Ordering::Relaxed);
        Named::deserialize(from).map(|named| Self(named.name))
    }
}

#[tokio::test(start_paused = true)]
async fn a_304_costs_no_parsing() {
    let (fake, client) = start(alex().page(PAY, json!({"name": "pay"}))).await;

    let first = client.get::<Counted>(&REPO, &[]).await.expect("a repo");
    let second = client.get::<Counted>(&REPO, &[]).await.expect("a repo");
    fake.edit(|github| github.put(PAY, json!({"name": "paid"})));
    let third = client.get::<Counted>(&REPO, &[]).await.expect("a repo");

    let value = |name: &str| Arc::new(Found::Whole(Counted(name.into())));
    assert_eq!(first, Fresh::New(value("pay")));
    // Whoever lost the first answer still gets it.
    assert_eq!(second, Fresh::Same(value("pay")));
    assert_eq!(third, Fresh::New(value("paid")));
    assert_eq!(PARSED.load(Ordering::Relaxed), 2);
}

#[tokio::test(start_paused = true)]
async fn an_etag_is_only_for_its_own_address() {
    let (fake, client) = start(alex().page(PAY, json!({"name": "pay"}))).await;

    for query in [&[][..], &[("branch", "feat/x")], &[]] {
        let answer = client.get::<Named>(&REPO, query).await;
        assert!(answer.is_ok(), "{answer:?}");
    }

    let sent = |seen: &Seen| seen.headers.contains_key("if-none-match");
    let sent: Vec<_> = asked(&fake).iter().map(sent).collect();
    assert_eq!(sent, [false, false, true]);
}

#[tokio::test(start_paused = true)]
async fn every_request_names_the_version_that_we_know() {
    let (fake, client) = repo(vec![pay()]).await;

    read(&client).await.expect("a repo");

    let headers = &asked(&fake)[0].headers;
    assert_eq!(headers["x-github-api-version"], "2026-03-10");
    assert_eq!(headers["accept"], "application/vnd.github+json");
    assert_eq!(headers["authorization"], format!("Bearer {MINE}"));
}

#[tokio::test(start_paused = true)]
async fn pages_are_read_until_the_last_one() {
    let (fake, client) = start(alex()).await;
    let next = format!("http://{API}/repositories/9/files?cursor=x%2Fy");
    fake.on("GET", API, FILES_PATH, with_next(list(&["a", "b"]), &next));
    fake.on("GET", API, "/repositories/9/files", list(&["c"]));

    let files = client
        .pages::<Named>(&FILES, &[], 100)
        .await
        .expect("files");

    let names: Vec<_> = whole(files).into_iter().map(|file| file.name).collect();
    assert_eq!(names, ["a", "b", "c"]);
    let addresses: Vec<_> = asked(&fake).iter().map(|x| x.url.to_string()).collect();
    let first = format!("http://{API}{FILES_PATH}?per_page=100");
    // The next address is GitHub's own, letter for letter.
    assert_eq!(addresses, [first, next]);
}

#[tokio::test(start_paused = true)]
async fn whoever_wants_less_learns_that_there_is_more() {
    for (most, count, requests) in [(1, 1, 1), (2, 2, 1), (3, 3, 2)] {
        let (fake, client) = start(alex()).await;
        let next = format!("http://{API}{FILES_PATH}?page=2");
        fake.on("GET", API, FILES_PATH, with_next(list(&["a", "b"]), &next));

        let files = client.pages::<Named>(&FILES, &[], most).await;

        let (files, missing) = files.expect("files").split();
        assert_eq!((files.len(), missing), (count, Some(Missing::Items)));
        assert_eq!(asked(&fake).len(), requests, "{most}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_foreign_next_page_is_refused() {
    for foreign in [
        "http://elsewhere.example.com/files?page=2".to_string(),
        format!("http://{API}:8080{FILES_PATH}?page=2"),
        format!("https://{API}{FILES_PATH}?page=2"),
        format!("http://{API}@elsewhere.example.com/files"),
        format!("http://someone@{API}{FILES_PATH}"),
        format!("http://{API}.example.com/files"),
        "/files?page=2".into(),
    ] {
        let (fake, client) = start(alex()).await;
        fake.on("GET", API, FILES_PATH, with_next(list(&["a"]), &foreign));

        let files = client.pages::<Named>(&FILES, &[], 100).await;

        let error = files.expect_err("should fail");
        assert!(matches!(error, Failed::Unreadable(_)), "{error:?}");
        assert_eq!(asked(&fake).len(), 1, "{foreign}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_list_can_be_inside_of_something() {
    let runs = json!({"total_count": 1, "workflow_runs": [{"name": "ci"}]});
    let odd = [
        json!({"total_count": 1}),
        json!({"message": "Something else"}),
        json!({"runs": [], "jobs": []}),
        json!(null),
    ];
    let (fake, client) = start(alex().page(FILES_PATH, runs)).await;

    let read = client.pages::<Named>(&FILES, &[], 100).await.expect("runs");
    assert_eq!(whole(read), [Named { name: "ci".into() }]);

    // Something that is no list must not look like an empty one.
    for odd in odd {
        fake.edit(|github| github.put(FILES_PATH, odd.clone()));
        let read = client.pages::<Named>(&FILES, &[], 100).await;
        assert!(matches!(read, Err(Failed::Unreadable(_))), "{odd}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_file_without_a_patch_stays_without_one() {
    #[derive(Deserialize)]
    struct File {
        changes: u32,
        patch: Option<String>,
    }
    let files = json!([{"changes": 2, "patch": "@@ -1 +1 @@"}, {"changes": 2617}]);
    let (_fake, client) = start(alex().page(FILES_PATH, files)).await;

    let files = client.pages::<File>(&FILES, &[], 100).await.expect("files");

    let (files, _) = files.split();
    let files = files.iter().map(|x| (x.changes, x.patch.is_some()));
    assert_eq!(files.collect::<Vec<_>>(), [(2, true), (2617, false)]);
}

#[tokio::test(start_paused = true)]
async fn an_answer_can_be_packed() {
    let (fake, client) = repo(vec![packed(br#"{"name": "pay"}"#)]).await;

    assert_eq!(read(&client).await.expect("a repo").name, "pay");
    assert_eq!(asked(&fake)[0].headers["accept-encoding"], "gzip");
}

#[tokio::test(start_paused = true)]
async fn a_packed_bomb_is_refused() {
    let bomb = [
        &br#"{"name": ""#[..],
        &vec![b'x'; 33 * 1024 * 1024],
        br#""}"#,
    ]
    .concat();
    let (_fake, client) = repo(vec![packed(&bomb)]).await;

    let error = read(&client).await.expect_err("should fail");

    let text = "GitHub's answer is too large (more than 32 MB).";
    assert_eq!(error, Failed::Unreadable(text.into()));
}

#[tokio::test(start_paused = true)]
async fn a_private_repo_looks_as_if_it_did_not_exist() {
    let (_fake, client) = start(alex()).await;

    let error = read(&client).await.expect_err("should fail");

    assert_eq!(error, Failed::NotFound);
    assert_eq!(
        error.to_string(),
        "Not found, or your login may not see it."
    );
}

#[tokio::test(start_paused = true)]
async fn a_repo_that_moved_is_not_followed() {
    let there = "http://elsewhere.example.com/";
    let (fake, client) = repo(vec![Reply::text(301, "").header("Location", there)]).await;

    let error = read(&client).await.expect_err("should fail");

    assert!(error.to_string().contains("renamed"), "{error}");
    assert_eq!(asked(&fake).len(), 1);
}

#[tokio::test(start_paused = true)]
async fn an_answer_that_makes_no_sense_is_named() {
    for odd in ["<html>Log in to the proxy</html>", "[]", ""] {
        let (_fake, client) = repo(vec![Reply::text(200, odd)]).await;
        let error = read(&client).await.expect_err("should fail");
        assert!(matches!(error, Failed::Unreadable(_)), "{odd}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_part_that_leads_elsewhere_is_not_asked_for() {
    let (fake, client) = start(alex()).await;

    let error = client.get::<Named>(&["repos", "..", "user"], &[]).await;

    assert!(matches!(error, Err(Failed::Refused(_))), "{error:?}");
    assert!(asked(&fake).is_empty());
}
