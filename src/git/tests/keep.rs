//! What is kept is what was in the file, byte for byte.

use std::fs;
use std::path::PathBuf;

use super::story::Story;
use super::undo::half;
use crate::git::MainMerged;
use crate::git::program::Times;

/// As it is in a commit.
pub fn bytes_in(story: &Story, commit: &impl ToString, file: &str) -> Vec<u8> {
    let name = format!("{}:{file}", commit.to_string());
    let output = story.world.try_git(story.folder.path(), &["show", &name]);
    assert!(output.status.success(), "{file} is not kept");
    output.stdout
}

/// Attributes come with the files of an agent, and tell Git to drop bytes.
#[tokio::test]
async fn attributes_change_nothing_in_what_is_kept() {
    let (story, _) = half().await;
    let rules = "* text\n*.id ident\n*.wide working-tree-encoding=UTF-16\n";
    let files: [(&str, &[u8]); 6] = [
        (".gitattributes", rules.as_bytes()),
        ("pic.dat", b"\x89PNG\r\n\x1a\n rest\r\n"),
        ("mine.id", b"x $Id: my own words $ y\n"),
        ("line\nbreak.id", b"$Id: more words $\r\n"),
        ("odd.wide", b"odd"),
        ("total.rs", b"solved\r\nby hand\n"),
    ];
    for (file, bytes) in files {
        story.write(file, bytes);
    }
    let folders = &story.world.folders;
    let open = folders.keep_open_changes(&story.folder).await;
    let open = open.expect("should keep").commit.expect("a commit");

    let undone = story.undo().await.expect("undone");

    let kept = undone.kept.expect("kept");
    for (file, bytes) in files {
        assert_eq!(bytes_in(&story, &open, file), bytes, "{file:?}");
        assert_eq!(bytes_in(&story, &kept, file), bytes, "{file:?}");
        assert!(file == "total.rs" || !story.path(file).exists());
    }
    assert_eq!(story.status(), "");
}

/// Git takes a file as unchanged if only these words are different.
#[tokio::test]
async fn words_that_git_does_not_look_at_are_kept_too() {
    let attributes = ("sub/.gitattributes", "*.id ident\n");
    let story = Story::with_files(&[attributes]).await;
    story.write("total.rs", "ours\n");
    let ours = story.commit(&story.start).await;
    let files = [("total.rs", "main\n"), ("sub/a.id", "x $Id$ y\n")];
    let main = story.main_moves(&files, &[]).await;
    let merged = story.merge(&ours, &main).await;
    assert!(matches!(merged, Ok(MainMerged::Conflict { .. })));
    let words = "x $Id: my own words $ y\n";
    story.write("sub/a.id", words);

    let kept = story.undo().await.expect("undone").kept.expect("kept");

    assert_eq!(bytes_in(&story, &kept, "sub/a.id"), words.as_bytes());
    assert_eq!(story.read("sub/a.id"), None);
}

#[tokio::test]
async fn what_is_not_kept_is_named() {
    let story = Story::new().await;
    let entry = format!("160000,{},lib", "1".repeat(40));
    let words = ["update-index", "--add", "--cacheinfo", &entry];
    story.world.git_in("repo", &words);
    let main = story.push_main("with a submodule").await;
    story.merge(&story.start, &main).await.expect("merge");
    story.git(&["update-index", "--skip-worktree", "src/tax.rs"]);
    for file in ["lib/work.rs", ".env", "git~1", "new.rs", "src/tax.rs"] {
        story.write(file, "text\n");
    }

    let folders = &story.world.folders;
    let kept = folders.keep_open_changes(&story.folder).await;

    let kept = kept.expect("should keep");
    let left_out = [".env", "git~1", "lib"].map(PathBuf::from);
    assert_eq!(kept.left_out, left_out);
    assert_eq!(kept.hidden, [PathBuf::from("src/tax.rs")]);
    bytes_in(&story, &kept.commit.expect("a commit"), "new.rs");
}

/// The user has loaded a submodule of main and worked in it.
#[tokio::test]
async fn a_submodule_with_work_in_it_is_left_alone() {
    let story = Story::with_files(&[("old.rs", "old\n")]).await;
    story.write("total.rs", "ours\n");
    let ours = story.commit(&story.start).await;
    for name in ["empty", "lib"] {
        let entry = format!("160000,{},{name}", "1".repeat(40));
        let words = ["update-index", "--add", "--cacheinfo", &entry];
        story.world.git_in("repo", &words);
    }
    story.push_main("with submodules").await;
    story.world.write("repo/total.rs", "main\n");
    story.world.git_in("repo", &["add", "total.rs"]);
    let main = story.push_main("and a change").await;
    let merged = story.merge(&ours, &main).await;
    assert!(matches!(merged, Ok(MainMerged::Conflict { .. })));
    assert!(story.path("empty").is_dir() && story.path("lib").is_dir());
    story.write("lib/work.rs", "work\n");

    let undone = story.undo().await.expect("undone");

    assert_eq!(undone.left_out, [PathBuf::from("lib")]);
    assert_eq!(story.read("lib/work.rs").as_deref(), Some("work\n"));
    assert!(!story.path("empty").exists());
    assert_eq!(story.head(), ours);
}

/// As with `git sparse-checkout`: a file that isn't there stays away, and one
/// that is there all the same is no work of the merge.
#[tokio::test]
async fn an_undo_leaves_files_alone_that_the_user_hides() {
    let files = [("wide/a.rs", "a\n"), ("wide/b.rs", "b\n")];
    let story = Story::with_files(&files).await;
    story.write("total.rs", "ours\n");
    let ours = story.commit(&story.start).await;
    for file in ["wide/a.rs", "wide/b.rs"] {
        story.git(&["update-index", "--skip-worktree", file]);
    }
    fs::remove_file(story.path("wide/a.rs")).expect("delete");
    story.write("wide/b.rs", "only here\n");
    let files = [("total.rs", "main\n"), ("wide/a.rs", "main\n")];
    let main = story.main_moves(&files, &[]).await;
    let merged = story.merge(&ours, &main).await;
    assert!(matches!(merged, Ok(MainMerged::Conflict { .. })));

    story.undo().await.expect("undone");

    assert_eq!(story.read("wide/a.rs"), None);
    assert_eq!(story.read("wide/b.rs").as_deref(), Some("only here\n"));
    let marks = story.git(&["ls-files", "-v", "wide"]);
    assert_eq!(marks, "S wide/a.rs\nS wide/b.rs");
}

/// The rules of the agent are gone after the undo, and those of before count.
#[tokio::test]
async fn a_file_that_is_ignored_again_stays_where_it_is() {
    let (story, _) = half().await;
    story.write("run.log", "of the user\n");
    story.write(".gitignore", "target\n");

    let undone = story.undo().await.expect("undone");

    assert_eq!(story.read("run.log").as_deref(), Some("of the user\n"));
    assert_eq!(undone.left_out, [PathBuf::from("run.log")]);
    assert_eq!(story.status(), "");
}

/// A power cut may not leave a name without what it names, or the other way.
#[tokio::test]
async fn the_name_of_what_is_kept_is_saved_at_once() {
    let mut story = Story::new().await;
    let log = story.world.path("log");
    let path = story.with_git(&format!("echo \"$*\" >> '{}'", log.display()));
    let more = [("PATH", path.as_os_str())];
    story.world.link_with(&more, Times::default()).await;
    story.write("new.rs", "new\n");

    let folders = &story.world.folders;
    let kept = folders.keep_open_changes(&story.folder).await;

    assert!(kept.expect("should keep").commit.is_some());
    let log = fs::read_to_string(log).expect("read");
    let mut names = log.lines().filter(|line| line.contains("refs/agent/kept/"));
    assert!(
        names.any(|line| line.contains("fsync=committed,reference") && line.contains("update-ref"))
    );
}
