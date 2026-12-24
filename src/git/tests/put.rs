//! Files are written only over what was looked at.

use std::fs;
use std::path::PathBuf;

use super::finish::in_conflict;
use super::merge::conflict;
use super::story::Story;
use crate::git::program::Times;
use crate::git::stops::watch;
use crate::git::{Commit, GitError, MainMerged, Refused};

/// Lets this happen right before the first Git command that has these words.
pub async fn right_before(story: &mut Story, words: &str, script: &str) {
    let done = story.world.path("done").display().to_string();
    let _ = std::fs::remove_file(&done);
    let folder = story.folder.path().display().to_string();
    let path = story.with_git(&format!(
        "case \" $* \" in *'{words}'*) if [ ! -e '{done}' ]; then\n\
         : > '{done}'; (cd '{folder}'; {script}); fi;; esac"
    ));
    let more = [("PATH", path.as_os_str())];
    story.world.link_with(&more, Times::default()).await;
}

fn cut_off<T>(why: Refused) -> Result<T, GitError> {
    Err(Refused::Unfinished(Box::new(why.into())).into())
}

/// With files of main that Git would save with other ends of lines.
async fn with_line_ends() -> (Story, Commit) {
    let story = Story::with_files(&[(".gitattributes", "*.txt text\n")]).await;
    let main = raw_on_main(&story, "one\r\ntwo\r\n").await;
    story.merge(&story.start, &main).await.expect("merge");
    let head = story.head();
    (story, head)
}

/// Puts `old.txt` and `run.txt`, a program, on main without a conversion.
async fn raw_on_main(story: &Story, text: &str) -> Commit {
    story.world.write("raw", text);
    let words = ["hash-object", "-w", "--no-filters", "../raw"];
    let id = story.world.git_in("repo", &words);
    for (kind, name) in [("100644", "old.txt"), ("100755", "run.txt")] {
        let entry = format!("{kind},{id},{name}");
        let words = ["update-index", "--add", "--cacheinfo", &entry];
        story.world.git_in("repo", &words);
    }
    story.push_main("as it is").await
}

#[tokio::test]
async fn main_can_change_a_file_with_other_line_ends() {
    let (story, ours) = with_line_ends().await;
    let nothing = story.try_commit(&ours).await.expect("commit");
    assert_eq!(nothing.commit, None, "nobody touched the program");
    let text = "one\r\ntwo\r\nthree\r\n";
    let main = raw_on_main(&story, text).await;

    let merged = story.merge(&ours, &main).await;

    assert!(matches!(merged, Ok(MainMerged::Done(_))), "{merged:?}");
    assert_eq!(story.read("old.txt").as_deref(), Some(text));
    assert_eq!(story.read("run.txt").as_deref(), Some(text));
}

#[tokio::test]
async fn an_undo_keeps_nothing_if_nobody_changed_anything() {
    let (story, ours) = with_line_ends().await;
    story.write("total.rs", "ours\n");
    let ours = story.commit(&ours).await;
    story.world.write("repo/total.rs", "main\n");
    story.world.git_in("repo", &["add", "total.rs"]);
    let main = raw_on_main(&story, "one\r\nmain\r\n").await;
    conflict(story.merge(&ours, &main).await);

    let undone = story.undo().await.expect("undone");

    assert_eq!(undone.kept, None);
    assert_eq!(story.read("old.txt").as_deref(), Some("one\r\ntwo\r\n"));
}

#[tokio::test]
async fn a_file_that_changes_before_anything_is_written_stops_the_merge() {
    let mut story = Story::new().await;
    let files = [("total.rs", "main\n"), ("new.rs", "main\n")];
    let main = story.main_moves(&files, &[]).await;
    right_before(&mut story, " checkout-index ", "echo mine > total.rs").await;

    let merged = story.merge(&story.start, &main).await;

    let touched = Refused::Touched(vec!["total.rs".into()]);
    assert_eq!(merged, Err(touched.into()));
    assert_eq!(story.read("total.rs").as_deref(), Some("mine\n"));
    assert_eq!(story.read("new.rs"), None);
    let folders = &story.world.folders;
    assert_eq!(folders.half_merge(&story.folder).await, Ok(None));
    assert!(!story.path(".git/cruisectl-files").exists());
}

/// Git was told to take this one as unchanged, since it is as in the commit.
#[tokio::test]
async fn a_file_with_other_line_ends_that_changes_can_be_tried_again() {
    let (mut story, ours) = with_line_ends().await;
    let main = raw_on_main(&story, "one\r\nmain\r\n").await;
    right_before(&mut story, " checkout-index ", "echo mine > old.txt").await;

    let merged = story.merge(&ours, &main).await;

    let touched = Refused::Touched(vec!["old.txt".into()]);
    assert_eq!(merged, Err(touched.into()));
    assert_eq!(story.read("old.txt").as_deref(), Some("mine\n"));
}

/// At the last moment: everything was compared already.
#[tokio::test]
async fn a_file_that_changes_while_others_are_written_is_not_lost() {
    for (script, file, why) in [
        (
            "echo mine > total.rs",
            "total.rs",
            Refused::Touched as fn(Vec<PathBuf>) -> Refused,
        ),
        ("echo mine > run.log", "run.log", Refused::InTheWay),
        (
            "rm src/tax.rs; mkdir src/tax.rs; echo mine > src/tax.rs/a",
            "src/tax.rs/a",
            |_| Refused::Touched(vec!["src/tax.rs".into()]),
        ),
    ] {
        let mut story = Story::new().await;
        let files = [
            ("a.rs", "main\n"),
            ("run.log", "main\n"),
            ("src/tax.rs", "main\n"),
            ("total.rs", "main\n"),
        ];
        let main = story.main_moves(&files, &[]).await;
        right_before(&mut story, " refs/agent/merge ", script).await;

        let merged = story.merge(&story.start, &main).await;

        assert_eq!(merged, cut_off(why(vec![file.into()])), "{script}");
        assert_eq!(story.read(file).as_deref(), Some("mine\n"), "{script}");
        let undone = story.undo().await.expect("undone");
        let kept = undone
            .kept
            .map(|kept| story.git(&["show", &format!("{kept}:{file}")]));
        let is_there = story.read(file).as_deref() == Some("mine\n");
        assert!(is_there || kept.as_deref() == Some("mine"), "{script}");
        assert_eq!(story.head(), story.start);
        story.merge(&story.start, &main).await.expect("merge");
    }
}

#[tokio::test]
async fn a_file_that_goes_while_others_are_written_is_named() {
    let mut story = Story::new().await;
    let files = [("a.rs", "main\n"), ("total.rs", "main\n")];
    let main = story.main_moves(&files, &[]).await;
    right_before(&mut story, " refs/agent/merge ", "rm total.rs").await;

    let merged = story.merge(&story.start, &main).await;

    let touched = Refused::Touched(vec!["total.rs".into()]);
    assert_eq!(merged, cut_off(touched));
    story.undo().await.expect("undone");
    story.merge(&story.start, &main).await.expect("merge");
}

/// Someone had the file open, and writes when it was moved away already.
#[tokio::test]
async fn a_file_that_changes_after_it_was_moved_away_is_not_lost() {
    let story = Story::new().await;
    let main = story.main_moves(&[("total.rs", "main\n")], &[]).await;
    let moved = story.path(".git/cruisectl-files/old/total.rs");
    let mut is_done = false;
    let write = move || {
        if !is_done && moved.exists() {
            fs::write(&moved, "late\n").expect("write");
            is_done = true;
        }
    };

    let merged = watch(write, Box::pin(story.merge(&story.start, &main))).await;

    assert_eq!(merged, cut_off(Refused::Touched(vec!["total.rs".into()])));
    assert_eq!(story.read("total.rs").as_deref(), Some("late\n"));
    let kept = story.undo().await.expect("undone").kept.expect("kept");
    assert_eq!(story.git(&["show", &format!("{kept}:total.rs")]), "late");
}

#[tokio::test]
async fn work_that_comes_during_an_undo_is_not_lost() {
    let (mut story, ours, main) = in_conflict().await;
    let tree = story.tree_of(&ours);
    // Before the files are read, and after that.
    for words in [" checkout-index ", &format!(" read-tree {tree}")] {
        right_before(&mut story, words, "echo late > total.rs").await;

        let undone = story.world.folders.undo_merge(&story.folder).await;

        let undone = if let Ok(undone) = undone {
            undone
        } else {
            let touched = Refused::Touched(vec!["total.rs".into()]);
            assert_eq!(undone, Err(touched.into()));
            assert_eq!(story.read("total.rs").as_deref(), Some("late\n"));
            story.undo().await
        };
        let kept = undone.expect("undone").kept.expect("kept");
        assert_eq!(story.git(&["show", &format!("{kept}:total.rs")]), "late");
        assert_eq!(story.head(), ours);
        conflict(story.merge(&ours, &main).await);
    }
}

/// Folders become files and the other way round, also with links.
#[tokio::test]
async fn files_and_folders_can_change_places() {
    let files = [
        ("lib/a.rs", "a\n"),
        ("lib/deep/b.rs", "b\n"),
        ("one", "one\n"),
    ];
    let story = Story::with_files(&files).await;
    let repo = story.world.path("repo");
    std::fs::remove_dir_all(repo.join("lib")).expect("delete");
    std::fs::remove_file(repo.join("one")).expect("delete");
    std::os::unix::fs::symlink("total.rs", repo.join("lib")).expect("link");
    let main = story.main_moves(&[("one/a.rs", "in one\n")], &[]).await;

    let merged = story.merge(&story.start, &main).await;

    assert!(matches!(merged, Ok(MainMerged::Done(_))), "{merged:?}");
    let link = std::fs::read_link(story.path("lib")).expect("a link");
    assert_eq!(link, PathBuf::from("total.rs"));
    assert_eq!(story.read("one/a.rs").as_deref(), Some("in one\n"));
    assert_eq!(story.status(), "");
}
