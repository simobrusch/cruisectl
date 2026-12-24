//! No merge commit leaves out what main has changed without a question.

use std::fs::{self, Permissions};
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

use super::finish::{ALL_OF_MAIN, in_conflict};
use super::merge::conflict;
use super::story::Story;
use super::unchecked::throw_away;
use crate::git::{Commit, GitError, Refused};

fn dropped<T>(files: &[&str]) -> Result<T, GitError> {
    let files = files.iter().map(PathBuf::from).collect();
    Err(GitError::Refused(Refused::Dropped(files)))
}

fn lines(fourth: &str, late: &str) -> String {
    let lines = (1..=20).map(|line| match line {
        4 => fourth.to_string(),
        15 => late.to_string(),
        line => line.to_string(),
    });
    lines.map(|line| line + "\n").collect()
}

/// Both sides change line 4 of `a.rs`, and main also line 15.
async fn with_two_changes() -> (Story, Commit, Commit) {
    let story = Story::with_files(&[("a.rs", &lines("4", "15"))]).await;
    story.write("a.rs", lines("ours", "15"));
    let ours = story.commit(&story.start).await;
    let main = story
        .main_moves(&[("a.rs", &lines("main", "late"))], &[])
        .await;
    conflict(story.merge(&ours, &main).await);
    (story, ours, main)
}

#[tokio::test]
async fn own_work_in_place_of_what_main_changed_asks() {
    let (story, ours, main) = in_conflict().await;
    throw_away(&story);
    story.write("src/tax.rs", "mine\n");
    story.git(&["commit", "--quiet", "--all", "-m", "mine"]);
    let head = story.head();

    let finished = story.finish(&ours, &main).await;

    assert_eq!(finished, dropped(&ALL_OF_MAIN));
    assert_eq!(story.head(), head);
}

#[tokio::test]
async fn a_solution_that_drops_another_change_of_the_file_asks() {
    let (story, ours, main) = with_two_changes().await;
    for lacks in [
        lines("both", "15"),
        lines("ours", "late"),
        lines("ours", "15"),
    ] {
        story.write("a.rs", &lacks);

        let finished = story.finish(&ours, &main).await;

        assert_eq!(finished, dropped(&["a.rs"]), "{lacks}");
        assert_eq!(story.head(), ours);
    }
    let folders = &story.world.folders;
    let agreed = ["a.rs".into()];
    let agreed = folders.finish_merge(&story.folder, &ours, &main, &agreed);
    agreed.await.expect("finish");
}

#[tokio::test]
async fn a_solution_with_all_of_main_asks_nothing() {
    for solved in ["main", "both", "ours\nmain", "main\nours"] {
        let (story, ours, main) = with_two_changes().await;
        // Work elsewhere in the file belongs to it.
        let text = lines(solved, "late").replace("20\n", "20\nmore\n");
        story.write("a.rs", text);

        let finished = story.finish(&ours, &main).await;

        assert!(finished.is_ok(), "{solved}: {finished:?}");
    }
}

/// The last line has no end, but the marks need lines of their own.
#[tokio::test]
async fn the_end_of_the_last_line_makes_no_difference() {
    for solved in ["main", "both", "both\n"] {
        let story = Story::new().await;
        story.write("total.rs", "ours");
        let ours = story.commit(&story.start).await;
        let main = story.main_moves(&[("total.rs", "main")], &[]).await;
        conflict(story.merge(&ours, &main).await);
        story.write("total.rs", solved);

        let finished = story.finish(&ours, &main).await;

        assert!(finished.is_ok(), "{solved:?}: {finished:?}");
    }
}

/// What main has changed moves along with the file.
#[tokio::test]
async fn a_file_that_was_renamed_later_keeps_what_main_changed() {
    let story = Story::with_files(&[("b.rs", &lines("4", "15"))]).await;
    story.write("total.rs", "ours\n");
    let ours = story.commit(&story.start).await;
    let files = [("total.rs", "main\n"), ("b.rs", &lines("4", "late"))];
    let main = story.main_moves(&files, &[]).await;
    conflict(story.merge(&ours, &main).await);
    story.write("total.rs", "both\n");
    fs::rename(story.path("b.rs"), story.path("c.rs")).expect("rename");

    let finished = story.finish(&ours, &main).await;

    assert!(finished.is_ok(), "{finished:?}");
}

/// Main has made a program of a file that is in conflict too.
#[tokio::test]
async fn a_solution_that_is_no_program_any_more_asks() {
    let story = Story::new().await;
    story.write("total.rs", "ours\n");
    let ours = story.commit(&story.start).await;
    let set = |file: PathBuf, mode| {
        let mode = Permissions::from_mode(mode);
        fs::set_permissions(file, mode).expect("mode");
    };
    set(story.world.path("repo/total.rs"), 0o755);
    let main = story.main_moves(&[("total.rs", "main\n")], &[]).await;
    conflict(story.merge(&ours, &main).await);
    story.write("total.rs", "both\n");
    set(story.path("total.rs"), 0o644);

    assert_eq!(story.finish(&ours, &main).await, dropped(&["total.rs"]));

    set(story.path("total.rs"), 0o755);
    story.finish(&ours, &main).await.expect("finish");
}
