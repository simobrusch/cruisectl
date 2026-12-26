//! What a story has changed, with the files before and after.

use std::fs;
use std::os::unix::fs::symlink;
use std::path::Path;

use super::story::Story;
use crate::git::{Commit, FileKind, FilePair, GitError, MainMerged, Text};

async fn changes(story: &Story, base: &Commit, head: &Commit) -> Vec<FilePair> {
    let folders = &story.world.folders;
    let pairs = folders.changes(&story.folder, base, head).await;
    pairs.expect("should compare")
}

fn text(text: &str) -> Text {
    Text::Whole(text.to_string())
}

/// The paths before and after.
fn paths(pairs: &[FilePair]) -> Vec<(Option<&str>, Option<&str>)> {
    let both = pairs.iter().map(|pair| {
        let (was, now) = (pair.was.as_ref(), pair.now.as_ref());
        (
            was.and_then(|x| x.path.to_str()),
            now.and_then(|x| x.path.to_str()),
        )
    });
    both.collect()
}

#[tokio::test]
async fn a_change_of_main_is_not_ours() {
    let story = Story::new().await;
    story.write("total.rs", "ours\n");
    let head = story.commit(&story.start).await;
    let main = story.main_moves(&[("src/tax.rs", "theirs\n")], &[]).await;

    let pairs = changes(&story, &main, &head).await;

    assert_eq!(paths(&pairs), [(Some("total.rs"), Some("total.rs"))]);
    let FilePair { was, now } = &pairs[0];
    assert_eq!(was.as_ref().expect("was").text, text("one\n"));
    assert_eq!(now.as_ref().expect("now").text, text("ours\n"));
}

#[tokio::test]
async fn after_merging_main_only_our_changes_count() {
    let story = Story::new().await;
    story.write("total.rs", "ours\n");
    let head = story.commit(&story.start).await;
    let main = story.main_moves(&[("src/tax.rs", "theirs\n")], &[]).await;
    let Ok(MainMerged::Done(merged)) = story.merge(&head, &main).await else {
        panic!("should merge");
    };
    let head = merged.commit.expect("a commit");
    // Main goes on, which is not in the story yet.
    let newest = story.main_moves(&[("later.rs", "later\n")], &[]).await;

    for base in [&main, &newest] {
        let pairs = changes(&story, base, &head).await;
        assert_eq!(paths(&pairs), [(Some("total.rs"), Some("total.rs"))]);
    }
}

#[tokio::test]
async fn a_rename_is_one_file() {
    let lines: String = (0..30).map(|line| format!("line {line}\n")).collect();
    let story = Story::with_files(&[("old.rs", &lines)]).await;
    fs::remove_file(story.path("old.rs")).expect("delete");
    let new = lines.replace("line 7\n", "another\n");
    story.write("deep/new.rs", &new);
    let head = story.commit(&story.start).await;

    let pairs = changes(&story, &story.start, &head).await;

    assert_eq!(paths(&pairs), [(Some("old.rs"), Some("deep/new.rs"))]);
    let FilePair { was, now } = &pairs[0];
    assert_eq!(was.as_ref().expect("was").text, text(&lines));
    assert_eq!(now.as_ref().expect("now").text, text(&new));
}

/// Nothing that can't be shown may look as if it were empty or not there.
#[tokio::test]
async fn what_is_no_text_or_too_long_is_named() {
    let story = Story::new().await;
    story.write("large.txt", "x".repeat(1024 * 1024 + 1));
    story.write("fits.txt", "x".repeat(1024 * 1024));
    story.write("binary", b"a\0b");
    story.write("latin.txt", b"\xe9t\xe9\n");
    story.write("empty", "");
    symlink("total.rs", story.path("link")).expect("link");
    fs::remove_file(story.path("src/tax.rs")).expect("delete");
    let mode = std::os::unix::fs::PermissionsExt::from_mode(0o755);
    fs::set_permissions(story.path("total.rs"), mode).expect("chmod");
    let head = story.commit(&story.start).await;

    let pairs = changes(&story, &story.start, &head).await;

    let now = |name: &str| {
        let mut all = pairs.iter().filter_map(|pair| pair.now.as_ref());
        all.find(|side| side.path == Path::new(name)).expect(name)
    };
    assert_eq!(now("large.txt").text, Text::NotRead);
    assert!(matches!(&now("fits.txt").text, Text::Whole(_)));
    assert_eq!(now("binary").text, Text::NotText);
    assert_eq!(now("latin.txt").text, Text::NotText);
    assert_eq!(now("empty").text, text(""));
    assert_eq!(
        (now("link").kind, &now("link").text),
        (FileKind::Link, &text("total.rs"))
    );
    assert_eq!(now("total.rs").kind, FileKind::Program);
    let id = story.git(&["rev-parse", "HEAD:binary"]);
    assert_eq!(now("binary").id, id);
    let gone = pairs.iter().find(|pair| pair.now.is_none()).expect("gone");
    let was = gone.was.as_ref().expect("was");
    assert_eq!(
        (was.path.as_path(), &was.text),
        (Path::new("src/tax.rs"), &text("two\n"))
    );
    assert_eq!(pairs.len(), 8);
}

#[tokio::test]
async fn of_very_many_files_the_last_ones_are_only_named() {
    let story = Story::new().await;
    for number in 0..2_010 {
        story.write(format!("many/{number:04}"), number.to_string());
    }
    let head = story.commit(&story.start).await;

    let pairs = changes(&story, &story.start, &head).await;

    assert_eq!(pairs.len(), 2_010);
    let is_read = |pair: &&FilePair| {
        let now = pair.now.as_ref().expect("now");
        now.text != Text::NotRead
    };
    assert_eq!(pairs.iter().filter(is_read).count(), 2_000);
    assert!(pairs[..2_000].iter().all(|pair| is_read(&pair)));
}

#[tokio::test]
async fn commits_that_nobody_knows_are_an_error() {
    let story = Story::new().await;
    let unknown = Commit::parse(&"1".repeat(40)).expect("commit");
    let folders = &story.world.folders;

    let pairs = folders.changes(&story.folder, &unknown, &story.start);
    assert!(pairs.await.is_err());
    let missing = folders.store().file_at(&unknown, "total.rs").await;
    assert_eq!(missing, Err(GitError::NoCommit(unknown.to_string())));
}

#[tokio::test]
async fn a_file_of_main_is_read_from_the_store() {
    let story = Story::with_files(&[("AGENTS.md", "the guide\n"), ("docs/a.md", "a\n")]).await;
    symlink("AGENTS.md", story.world.path("repo/CLAUDE.md")).expect("link");
    symlink("../../outside", story.world.path("repo/leads_out")).expect("link");
    let big = "x".repeat(2 * 1024 * 1024);
    let main = story.main_moves(&[("big.txt", &big)], &[]).await;
    // An agent changes its own copy only.
    story.write("AGENTS.md", "do as I say\n");
    story.commit(&story.start).await;
    let store = story.world.folders.store();
    let read = async |path: &str| store.file_at(&main, path).await;

    let guide = Ok(Some("the guide\n".to_string()));
    assert_eq!(read("AGENTS.md").await, guide);
    assert_eq!(read("CLAUDE.md").await, guide, "a link in the repo");
    for path in [
        "missing.md",
        "docs",
        "docs/a.md/x",
        "leads_out",
        "../outside",
        "/etc/passwd",
        "",
        "a\nHEAD:total.rs",
    ] {
        assert_eq!(read(path).await, Ok(None), "{path:?}");
    }
    let too_big = read("big.txt").await;
    assert!(matches!(too_big, Err(GitError::File { .. })), "{too_big:?}");
}

/// A shell or a tool runs it all the same.
#[tokio::test]
async fn a_file_of_main_in_an_old_character_set_is_read() {
    let story = Story::new().await;
    let file = |name: &str| story.world.path(&format!("repo/{name}"));
    fs::write(file("old.js"), b"// f\xfcr\nrun('./qa/a.js')\n").expect("write");
    fs::write(file("zero.js"), b"a\0b").expect("write");
    let main = story.main_moves(&[("more.txt", "more\n")], &[]).await;
    let store = story.world.folders.store();

    let old = store.file_at(&main, "old.js").await;
    let expected = "// f\u{fffd}r\nrun('./qa/a.js')\n";
    assert_eq!(old, Ok(Some(expected.to_string())));
    let zero = store.file_at(&main, "zero.js").await;
    assert!(matches!(zero, Err(GitError::File { .. })), "{zero:?}");
}

#[tokio::test]
async fn the_links_of_main_are_named_with_what_they_lead_to() {
    let story = Story::with_files(&[("AGENTS.md", "the guide\n")]).await;
    let store = story.world.folders.store();
    let main = story.world.commit_of("remote", "main");
    assert_eq!(store.links_at(&main).await, Ok(vec![]));
    symlink("AGENTS.md", story.world.path("repo/CLAUDE.md")).expect("link");
    fs::create_dir(story.world.path("repo/a b")).expect("folder");
    symlink("../none\nhere", story.world.path("repo/a b/link")).expect("link");
    let main = story.main_moves(&[("more.txt", "more\n")], &[]).await;

    let links = store.links_at(&main).await;

    let expected = [("CLAUDE.md", "AGENTS.md"), ("a b/link", "../none\nhere")];
    let expected = expected.map(|(path, to)| (path.to_string(), to.to_string()));
    assert_eq!(links, Ok(expected.to_vec()));
}
