//! The same files always have the same ID.

use std::fs;
use std::os::unix::fs::symlink;

use super::story::Story;
use super::world::has_sandbox;
use crate::git::{GitError, Refused};

#[tokio::test]
async fn it_does_not_matter_who_staged_what() {
    let story = Story::new().await;
    story.write("total.rs", "changed\n");
    story.write("new.rs", "new\n");
    story.write("run.log", "ignored\n");
    let expected = story.tree().await;
    assert_eq!(
        story.git(&["diff", "--cached", "--name-only"]),
        "",
        "only looks"
    );

    for words in [
        &["add", "new.rs"][..],
        &["add", "--all"],
        &["add", "--force", "run.log"],
        &["reset", "--quiet"],
        &["rm", "--quiet", "--cached", "src/tax.rs"],
        &["add", "--intent-to-add", "new.rs"],
    ] {
        story.git(words);
        assert_eq!(story.tree().await, expected, "{words:?}");
    }
    story.git(&["reset", "--quiet"]);
    let committed = story.try_commit(&story.start).await.expect("commit");
    assert_eq!(committed.tree, expected);
    assert_eq!(story.tree_of(&story.head()), expected);
    assert_eq!(story.tree().await, expected, "and after the commit");
}

/// The agent has taken `dist` out of Git, but not told anyone.
#[tokio::test]
async fn commits_of_the_agent_do_not_change_it() {
    let story = Story::with_files(&[("dist/app.js", "built\n")]).await;
    if !has_sandbox(&story.world.git) {
        return;
    }
    let agent = story.world.prepare(&story.folder).await;
    story.write(".gitignore", "target\n*.log\ndist\n");
    let ask = |words: &[&str]| story.world.agent_git(&agent, words);
    ask(&["rm", "--quiet", "-r", "--cached", "dist"]);
    ask(&["add", ".gitignore"]);
    ask(&["commit", "--quiet", "-m", "no dist"]);

    let tree = story.tree().await;

    let committed = story.try_commit(&story.start).await.expect("commit");
    assert_eq!(committed.tree, tree);
    assert!(
        !story
            .files_in(tree.as_str())
            .contains(&"dist/app.js".into())
    );
    assert!(story.path("dist/app.js").exists());
}

#[tokio::test]
async fn every_change_gives_another_one() {
    let story = Story::new().await;
    let mut seen = vec![story.tree().await];
    let mut look = async |name: &str| {
        let tree = story.tree().await;
        assert!(!seen.contains(&tree), "{name}");
        seen.push(tree);
    };
    story.write("total.rs", "two\n");
    look("content of the same length").await;
    let file = story.path("total.rs");
    let mode = std::os::unix::fs::PermissionsExt::from_mode(0o755);
    fs::set_permissions(&file, mode).expect("chmod");
    look("may be run").await;
    fs::remove_file(&file).expect("delete");
    look("gone").await;
    symlink("src/tax.rs", &file).expect("link");
    look("a link").await;
    fs::remove_file(&file).expect("delete");
    story.write("total.rs/inside.rs", "one\n");
    look("a folder in its place").await;
    fs::remove_dir_all(story.path("src")).expect("delete");
    story.write("src", "a file\n");
    look("a file in the place of a folder").await;
}

/// `git add` would write each version of each file into the Git folder.
#[tokio::test]
async fn looking_leaves_nothing_behind() {
    let story = Story::new().await;
    story.write("new.rs", "new\n");
    let objects = || story.git(&["count-objects"]);
    let (before, index) = (objects(), fs::read(story.path(".git/index")).expect("read"));

    story.tree().await;

    assert_eq!(objects(), before);
    assert_eq!(fs::read(story.path(".git/index")).expect("read"), index);
    assert_eq!(story.world.leftovers(), 0);
}

/// Git shows such files as changed, although nobody touched them.
#[tokio::test]
async fn files_with_other_line_ends_than_agreed_count_as_they_are() {
    let story = Story::with_files(&[
        ("old.txt", "one\r\ntwo\r\n"),
        ("run.bat", "one\ntwo\n"),
        (".gitattributes", "*.txt text\n*.bat eol=crlf\n"),
    ])
    .await;
    // The file of the user's own repo went through Git, so put it in as it is.
    let raw = "one\r\ntwo\r\n";
    story.world.write("raw", raw);
    let id = story
        .world
        .git_in("repo", &["hash-object", "-w", "--no-filters", "../raw"]);
    let entry = format!("100644,{id},old.txt");
    story
        .world
        .git_in("repo", &["update-index", "--cacheinfo", &entry]);
    let main = story.push_main("as it is").await;
    let merged = story.merge(&story.start, &main).await;
    merged.expect("should merge");
    assert_eq!(story.read("old.txt").as_deref(), Some(raw));
    assert_eq!(story.read("run.bat").as_deref(), Some(raw));

    assert_eq!(story.tree().await, story.tree_of(&story.head()));
}

#[tokio::test]
async fn a_huge_file_is_refused_before_it_is_read() {
    let story = Story::new().await;
    for name in ["huge.bin", "total.rs"] {
        let file = fs::File::create(story.path(name)).expect("create");
        file.set_len(1 << 40).expect("a terabyte without content");

        let tree = story.world.folders.tree(&story.folder).await;

        let refused = Refused::FileTooBig(name.into());
        assert_eq!(tree, Err(GitError::Refused(refused)));
        fs::write(story.path(name), "small\n").expect("write");
    }
    story.tree().await;
}

/// Git would leave out what is in there, and be content.
#[tokio::test]
async fn a_folder_that_nobody_can_open_is_an_error() {
    let story = Story::new().await;
    story.write("closed/work.rs", "work\n");
    let set = |mode| {
        let mode = std::os::unix::fs::PermissionsExt::from_mode(mode);
        fs::set_permissions(story.path("closed"), mode).expect("chmod");
    };
    set(0o000);

    let tree = story.world.folders.tree(&story.folder).await;
    let committed = story.try_commit(&story.start).await;

    set(0o755);
    assert!(
        tree.is_err() && committed.is_err(),
        "{tree:?} {committed:?}"
    );
    assert_eq!(story.head(), story.start);
}
