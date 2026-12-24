//! What a pull request changes.

use std::time::Duration;

use serde_json::Value;
use tokio::time::{Instant, advance, timeout};

use super::*;
use crate::domain::{ChangeBody, ChangeKind, Changes, FileChange, PrId};
use crate::github::changes::read as read_changes;
use crate::github::reader::Reader;
use crate::ports::LOOK_LIMIT;

const PULL: &str = "/repos/shop/pay/pulls/7";
const FILES: &str = "/repos/shop/pay/pulls/7/files";
const PATCH: &str = "@@ -1 +1,2 @@\n-old\n+new\n+more";

fn pull(head: &str, files: usize) -> Value {
    json!({"head": {"sha": head}, "base": {"sha": "b00c"}, "changed_files": files})
}

/// A file as GitHub describes it, without a patch.
fn file(name: &str, status: &str, added: u32, removed: u32) -> Value {
    json!({
        "sha": "bbcd538c8e72b8c175046e27cc8f907076331401",
        "filename": name,
        "status": status,
        "additions": added,
        "deletions": removed,
        "changes": added + removed,
    })
}

fn patched(name: &str, patch: &str) -> Value {
    let mut file = file(name, "modified", 2, 1);
    file["patch"] = patch.into();
    file
}

fn at_seven() -> PrId {
    PrId {
        repo: "shop/pay".into(),
        number: 7,
    }
}

async fn read_seven(client: &Client) -> Result<Changes, Failed> {
    read_changes(&Reader::new(client.clone()).for_user(), &at_seven()).await
}

/// The changes of a pull request with these files.
async fn with_files(files: Vec<Value>) -> Changes {
    let data = alex().page(PULL, pull("a1", files.len()));
    let (_fake, client) = start(data.page(FILES, files.into())).await;
    read_seven(&client).await.expect("changes")
}

/// The only file that changed.
async fn with_file(file: Value) -> FileChange {
    let mut changes = with_files(vec![file]).await;
    assert_eq!(changes.files.len(), 1);
    changes.files.remove(0)
}

/// Page after page of the files, with one file on each.
fn page(number: usize, all: usize) -> Reply {
    let files = json!([patched(&format!("{number}.rs"), PATCH)]);
    let reply = Reply::json(200, &files);
    let next = format!("<http://{API}{FILES}?page={}>; rel=\"next\"", number + 1);
    if number == all {
        reply
    } else {
        reply.header("Link", &next)
    }
}

fn too_slow() -> Reply {
    Reply::text(503, "").after(Duration::from_secs(60))
}

/// The paths that were asked for after the login.
fn paths(fake: &Fake) -> Vec<String> {
    let path = |seen: &Seen| seen.url.path().to_string();
    asked(fake).iter().map(path).collect()
}

fn texts(body: &ChangeBody) -> Vec<&str> {
    let ChangeBody::Rows(hunks) = body else {
        panic!("no rows: {body:?}");
    };
    let rows = hunks.iter().flat_map(|hunk| &hunk.lines);
    rows.map(|row| row.text.as_str()).collect()
}

#[tokio::test(start_paused = true)]
async fn files_come_with_their_lines_and_the_commit() {
    let changes = with_files(vec![patched("src/pay.rs", PATCH)]).await;

    assert_eq!((changes.head.0.as_str(), changes.is_cut), ("a1", false));
    let file = &changes.files[0];
    assert_eq!((file.path.as_str(), &file.old_path), ("src/pay.rs", &None));
    assert_eq!(
        (file.kind, file.added, file.removed),
        (ChangeKind::Modified, 2, 1)
    );
    assert_eq!(texts(&file.body), ["old", "new", "more"]);
}

#[tokio::test(start_paused = true)]
async fn a_rename_is_not_empty() {
    let renamed = |added| {
        let mut file = file("src/new.rs", "renamed", added, 0);
        file["previous_filename"] = "src/old.rs".into();
        file
    };

    let file = with_file(renamed(0)).await;
    assert_eq!(file.old_path.as_deref(), Some("src/old.rs"));
    assert_eq!(
        (file.kind, file.body),
        (ChangeKind::Renamed, ChangeBody::OnlyRenamed)
    );
    // With changes, but too many to show.
    assert_eq!(with_file(renamed(9000)).await.body, ChangeBody::TooLarge);
}

#[tokio::test(start_paused = true)]
async fn a_large_file_says_so() {
    let file = with_file(file("Cargo.lock", "modified", 2617, 12)).await;

    assert_eq!((file.added, file.removed), (2617, 12));
    assert_eq!(file.body, ChangeBody::TooLarge);
}

/// GitHub doesn't say why there is no patch, so nothing else is claimed.
#[tokio::test(start_paused = true)]
async fn a_file_without_lines_is_not_explained_by_a_guess() {
    for (status, kind) in [
        ("added", ChangeKind::Added),
        ("removed", ChangeKind::Removed),
        ("modified", ChangeKind::Modified),
        ("changed", ChangeKind::Other),
        ("something-new", ChangeKind::Other),
    ] {
        let mut file = file("logo.png", status, 0, 0);
        if status == "modified" {
            // As GitHub describes a file of which only the rights changed.
            file["sha"] = Value::Null;
        }
        let file = with_file(file).await;
        assert_eq!(
            (file.kind, file.body),
            (kind, ChangeBody::NoPatch),
            "{status}"
        );
    }
}

/// Git has one name for all files without content.
#[tokio::test(start_paused = true)]
async fn an_empty_file_is_known_as_empty() {
    let mut empty = file("src/mod.rs", "added", 0, 0);
    empty["sha"] = "e69de29bb2d1d6434b8b29ae775ad8c2e48c5391".into();

    assert_eq!(with_file(empty).await.body, ChangeBody::Rows(Vec::new()));
}

#[tokio::test(start_paused = true)]
async fn a_patch_with_escape_codes_is_harmless() {
    let bad = "a\u{1b}]0;title\u{7}b\u{202e}c\u{1b}[31md";
    let patch = format!("@@ -1 +1 @@ {bad}\n-{bad}\n+{bad}");
    let mut file = patched(&format!("src/{bad}.rs"), &patch);
    file["status"] = "renamed".into();
    file["previous_filename"] = bad.into();

    let file = with_file(file).await;

    let shown = format!("{:?} {:?}", texts(&file.body), file.body);
    let all = [shown, file.path, file.old_path.expect("an old path")].concat();
    // `Debug` would write them as codes.
    for code in ['\u{1b}', '\u{7}', '\u{202e}'] {
        assert!(!all.contains(code), "{all}");
        let written = code.escape_debug().to_string();
        assert!(!all.contains(&written), "{all}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_patch_that_makes_no_sense_spoils_only_its_file() {
    let files = vec![patched("a.rs", "no header"), patched("b.rs", PATCH)];

    let changes = with_files(files).await;

    assert_eq!(changes.files[0].body, ChangeBody::Unreadable);
    assert_eq!(texts(&changes.files[1].body), ["old", "new", "more"]);
}

#[tokio::test(start_paused = true)]
async fn three_thousand_files_say_cut() {
    let page = |number: usize| {
        let files = (0..100).map(|at| patched(&format!("src/{number}/{at}.rs"), PATCH));
        let reply = Reply::json(200, &files.collect());
        let next = format!("<http://{API}{FILES}?page={}>; rel=\"next\"", number + 1);
        match number {
            30 => reply,
            _ => reply.header("Link", &next),
        }
    };
    for (all, is_cut) in [(4000, true), (3000, false)] {
        let (fake, client) = start(alex().page(PULL, pull("a1", all))).await;
        (1..=30).for_each(|number| fake.on("GET", API, FILES, page(number)));

        let changes = read_seven(&client).await.expect("changes");

        // GitHub stops there and has no next page.
        assert_eq!((changes.files.len(), changes.is_cut), (3000, is_cut));

        // So nothing more will ever come for this commit.
        advance(Duration::from_secs(3600)).await;
        let before = asked(&fake).len();
        assert_eq!(read_seven(&client).await.expect("changes"), changes);
        assert_eq!(asked(&fake).len(), before + 1);
    }
}

/// The program has to take it through a socket and keep it on the screen.
#[tokio::test(start_paused = true)]
async fn very_many_lines_leave_out_the_last_files() {
    let rows = 15_000;
    let long = format!("@@ -0,0 +1,{rows} @@{}", "\n+some line".repeat(rows));
    let names = ["a.rs", "b.rs", "c.rs", "d.rs", "e.rs"];
    let mut files: Vec<_> = names.map(|name| patched(name, &long)).into();
    files.push(patched("small.rs", PATCH));

    let changes = with_files(files).await;

    let has_lines = |file: &FileChange| matches!(file.body, ChangeBody::Rows(_));
    let shown: Vec<_> = changes.files.iter().map(has_lines).collect();
    // A small one still has room.
    assert_eq!(shown, [true, true, true, false, false, true]);
    assert_eq!(changes.files[3].body, ChangeBody::TooLarge);
}

#[tokio::test(start_paused = true)]
async fn very_long_lines_leave_out_files_too() {
    let long = format!(
        "@@ -0,0 +1,900 @@{}",
        format!("\n+{}", "x".repeat(1900)).repeat(900)
    );
    let files: Vec<_> = ["a", "b", "c"].map(|name| patched(name, &long)).into();

    let changes = with_files(files).await;

    let text = |file: &FileChange| matches!(file.body, ChangeBody::Rows(_));
    let shown: Vec<_> = changes.files.iter().map(text).collect();
    assert_eq!(shown, [true, true, false]);
    let size = serde_json::to_string(&changes).expect("JSON").len();
    assert!(size < crate::protocol::MAX_FRAME, "{size}");
}

#[tokio::test(start_paused = true)]
async fn a_second_look_costs_one_request() {
    let files = json!([patched("a.rs", PATCH)]);
    let (fake, client) = start(alex().page(PULL, pull("a1", 1)).page(FILES, files)).await;

    let first = read_seven(&client).await.expect("changes");
    let before = asked(&fake).len();
    let second = read_seven(&client).await.expect("changes");

    assert_eq!(first, second);
    let later = &asked(&fake)[before..];
    assert_eq!(later.len(), 1, "{later:?}");
    // And that one is free if nothing changed.
    assert_eq!(later[0].url.path(), PULL);
    assert!(later[0].headers.contains_key("if-none-match"));
}

/// One bad moment of GitHub must not hide files until the next push, but the open
/// view must not read them again every few seconds either.
#[tokio::test(start_paused = true)]
async fn a_list_that_was_cut_by_a_slow_answer_is_completed_later() {
    let (fake, client) = start(alex().page(PULL, pull("a1", 2))).await;
    for reply in [page(1, 2), too_slow(), page(1, 2), page(2, 2)] {
        fake.on("GET", API, FILES, reply);
    }

    let first = read_seven(&client).await.expect("changes");
    assert_eq!((first.files.len(), first.is_cut), (1, true));
    advance(Duration::from_secs(9 * 60)).await;
    let before = asked(&fake).len();
    assert_eq!(read_seven(&client).await.expect("changes"), first);
    assert_eq!(asked(&fake).len(), before + 1);

    advance(Duration::from_secs(2 * 60)).await;
    let later = read_seven(&client).await.expect("changes");
    assert_eq!((later.files.len(), later.is_cut), (2, false));
}

#[tokio::test(start_paused = true)]
async fn a_worse_answer_does_not_replace_a_better_one() {
    let (fake, client) = start(alex().page(PULL, pull("a1", 3))).await;
    let trouble = || Reply::text(500, "");
    for reply in [page(1, 3), page(2, 3), too_slow(), page(1, 3), too_slow()] {
        fake.on("GET", API, FILES, reply);
    }
    let first = read_seven(&client).await.expect("changes");
    assert_eq!((first.files.len(), first.is_cut), (2, true));

    // First only one file, then none at all.
    for _ in 0..2 {
        advance(Duration::from_secs(11 * 60)).await;
        assert_eq!(read_seven(&client).await.as_ref(), Ok(&first));
        let before = asked(&fake).len();
        assert_eq!(read_seven(&client).await.as_ref(), Ok(&first));
        assert_eq!(asked(&fake).len(), before + 1, "not again at once");
        (0..9).for_each(|_| fake.on("GET", API, FILES, trouble()));
    }
}

/// Otherwise the engine would stop waiting, and the next look would begin anew.
#[tokio::test(start_paused = true)]
async fn a_long_list_from_a_slow_github_is_shown_in_part() {
    for seconds in [1, 2, 5] {
        let slowly = |reply: Reply| reply.after(Duration::from_secs(seconds));
        let (fake, client) = start(alex()).await;
        for _ in 0..3 {
            let pull = Reply::json(200, &pull("a1", 40));
            fake.on("GET", API, PULL, slowly(pull));
        }
        (1..=40).for_each(|number| fake.on("GET", API, FILES, slowly(page(number, 40))));

        let read = timeout(LOOK_LIMIT, read_seven(&client)).await;

        let changes = read.expect("in time").expect("changes");
        assert!(changes.is_cut, "{seconds}");
        let most = 25 / usize::try_from(seconds).expect("small");
        let count = changes.files.len();
        assert!(count > 0 && count + 2 >= most - 1, "{seconds}: {count}");
        let before = asked(&fake).len();
        assert_eq!(read_seven(&client).await, Ok(changes));
        assert_eq!(asked(&fake).len(), before + 1);
    }
}

/// The user hears why, and not only that nothing came.
#[tokio::test(start_paused = true)]
async fn all_questions_together_end_in_time() {
    let (fake, client) = start(alex()).await;
    let pull = || Reply::json(200, &pull("a1", 40));
    fake.on("GET", API, PULL, pull());
    fake.on("GET", API, PULL, pull().after(Duration::from_secs(60)));
    let slowly = |reply: Reply| reply.after(Duration::from_secs(2));
    (1..=40).for_each(|number| fake.on("GET", API, FILES, slowly(page(number, 40))));
    let begin = Instant::now();

    let read = read_seven(&client).await;

    assert!(matches!(read, Err(Failed::NoAnswer(_))), "{read:?}");
    assert!(begin.elapsed() < LOOK_LIMIT, "{:?}", begin.elapsed());
}

#[tokio::test(start_paused = true)]
async fn a_push_that_leaves_no_time_ends_with_a_word() {
    let slowly = |reply: Reply| reply.after(Duration::from_secs(2));
    let (fake, client) = start(alex()).await;
    for head in ["a1", "b2", "b2"] {
        fake.on("GET", API, PULL, slowly(Reply::json(200, &pull(head, 40))));
    }
    (1..=40).for_each(|number| fake.on("GET", API, FILES, slowly(page(number, 40))));
    let begin = Instant::now();

    let read = read_seven(&client).await;

    assert!(matches!(read, Err(Failed::Conflict(_))), "{read:?}");
    assert!(begin.elapsed() < LOOK_LIMIT, "{:?}", begin.elapsed());
}

#[tokio::test(start_paused = true)]
async fn a_new_head_or_base_is_read_anew() {
    let one = json!([patched("a.rs", PATCH)]);
    let (fake, client) = start(alex().page(PULL, pull("a1", 1)).page(FILES, one)).await;
    read_seven(&client).await.expect("changes");

    fake.edit(|github| {
        github.put(PULL, pull("b2", 1));
        github.put(FILES, json!([patched("b.rs", PATCH)]));
    });
    let changes = read_seven(&client).await.expect("changes");
    assert_eq!(
        (changes.head.0.as_str(), changes.files[0].path.as_str()),
        ("b2", "b.rs")
    );

    // The same commit against another branch changes something else.
    fake.edit(|github| {
        let mut other = pull("b2", 1);
        other["base"]["sha"] = "f00d".into();
        github.put(PULL, other);
        github.put(FILES, json!([patched("c.rs", PATCH)]));
    });
    let changes = read_seven(&client).await.expect("changes");
    assert_eq!(
        (changes.head.0.as_str(), changes.files[0].path.as_str()),
        ("b2", "c.rs")
    );
}

/// Without this, the lines of one commit would stand under the name of another.
#[tokio::test(start_paused = true)]
async fn a_push_while_the_files_are_read_starts_again() {
    let (fake, client) = start(alex()).await;
    for head in ["a1", "b2", "b2"] {
        fake.on("GET", API, PULL, Reply::json(200, &pull(head, 1)));
    }
    for name in ["mixed.rs", "whole.rs"] {
        let files = json!([patched(name, PATCH)]);
        fake.on("GET", API, FILES, Reply::json(200, &files));
    }

    let changes = read_seven(&client).await.expect("changes");

    assert_eq!(
        (changes.head.0.as_str(), changes.files[0].path.as_str()),
        ("b2", "whole.rs")
    );
    assert_eq!(paths(&fake), [PULL, FILES, PULL, FILES, PULL]);
}

#[tokio::test(start_paused = true)]
async fn one_push_after_another_ends_with_a_word() {
    let (fake, client) = start(alex()).await;
    for number in 0..9 {
        let head = format!("a{number}");
        fake.on("GET", API, PULL, Reply::json(200, &pull(&head, 1)));
        let files = json!([patched("a.rs", PATCH)]);
        fake.on("GET", API, FILES, Reply::json(200, &files));
    }

    let error = read_seven(&client).await.expect_err("should fail");

    assert!(matches!(&error, Failed::Conflict(_)), "{error:?}");
    let text = "New commits came while this was read. cruisectl tries it again soon.";
    assert_eq!(error.to_string(), text);
    assert_eq!(paths(&fake).len(), 5);
}

#[tokio::test(start_paused = true)]
async fn what_cannot_be_read_is_an_error_and_not_empty() {
    // No such pull request, or files that are none.
    let (_fake, client) = start(alex()).await;
    assert_eq!(read_seven(&client).await, Err(Failed::NotFound));

    let odd = json!([{"filename": "a.rs"}]);
    let (_fake, client) = start(alex().page(PULL, pull("a1", 1)).page(FILES, odd)).await;
    let read = read_seven(&client).await;
    assert!(matches!(read, Err(Failed::Unreadable(_))), "{read:?}");

    // GitHub counts more than it lists.
    let few = json!([]);
    let (_fake, client) = start(alex().page(PULL, pull("a1", 2)).page(FILES, few)).await;
    assert!(read_seven(&client).await.expect("changes").is_cut);
}

#[tokio::test(start_paused = true)]
async fn a_repo_without_an_owner_is_not_asked_for() {
    let (fake, client) = start(alex()).await;
    let pr = PrId {
        repo: "pay".into(),
        number: 7,
    };

    let read = read_changes(&Reader::new(client).for_user(), &pr).await;

    assert!(matches!(read, Err(Failed::Refused(_))), "{read:?}");
    assert!(asked(&fake).is_empty());
}
