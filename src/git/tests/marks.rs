//! No commit with marks of a conflict is pushed, whatever else is known.

use std::path::PathBuf;

use super::finish::in_conflict;
use super::merge::conflict;
use super::story::Story;
use super::unchecked::throw_away;
use crate::git::{Commit, GitError, Refused};

const HALF: &str = "a\n<<<<<<< one\nb\n=======\nc\n>>>>>>> two\n";

fn marks<T>(files: &[&str]) -> Result<T, GitError> {
    let files = files.iter().map(PathBuf::from).collect();
    Err(GitError::Refused(Refused::Markers(files)))
}

fn commit(story: &Story, message: &str) {
    story.git(&["add", "--all"]);
    story.git(&["commit", "--quiet", "-m", message]);
}

/// Main has nothing else than a conflict and a new file that Git ignores, so
/// `--all` leaves that one out.
async fn with_an_ignored_file() -> (Story, Commit, Commit) {
    let story = Story::new().await;
    story.write("total.rs", "ours\n");
    let ours = story.commit(&story.start).await;
    let files = [("total.rs", "theirs\n"), ("kept.log", "main has it\n")];
    let main = story.main_moves(&files, &[]).await;
    conflict(story.merge(&ours, &main).await);
    (story, ours, main)
}

#[tokio::test]
async fn marks_next_to_an_ignored_file_are_not_pushed() {
    let (story, _, _) = with_an_ignored_file().await;
    story.git(&["commit", "--quiet", "--all", "-m", "all"]);

    let pushed = story.world.push(&story.folder).await;

    assert_eq!(pushed, Err(GitError::Refused(Refused::MergeWaits)));
}

#[tokio::test]
async fn marks_that_were_committed_while_a_merge_waits_are_not_pushed() {
    let steps: [fn(&Story); 3] = [
        |story| {
            story.git(&["commit", "--quiet", "--all", "-m", "all"]);
        },
        |story| {
            story.git(&["commit", "--quiet", "-m", "one", "--", "total.rs"]);
            throw_away(story);
        },
        |story| {
            story.git(&["add", "--all"]);
            story.git(&["commit", "--quiet", "--amend", "-m", "amended"]);
        },
    ];
    for step in steps {
        let (story, _, _) = in_conflict().await;
        step(&story);

        let pushed = story.world.push(&story.folder).await;

        assert_eq!(pushed, Err(GitError::Refused(Refused::MergeWaits)));
    }
}

#[tokio::test]
async fn a_solution_without_an_ignored_file_of_main_can_be_finished() {
    let (story, ours, main) = with_an_ignored_file().await;
    story.write("total.rs", "both\n");
    story.git(&["commit", "--quiet", "--all", "-m", "solved"]);

    let finished = story.finish(&ours, &main).await.expect("finish");

    let commit = finished.commit.expect("a commit");
    assert_eq!(story.parents(&commit)[1], main);
    assert!(story.files_in(commit.as_str()).contains(&"kept.log".into()));
    story.world.push(&story.folder).await.expect("push");
}

#[tokio::test]
async fn marks_in_a_commit_are_not_pushed() {
    let story = Story::new().await;
    story.write("total.rs", HALF);
    story.write("other.rs", HALF.replace('\n', "\r\n"));
    story.write("rest.rs", "both\n>>>>>>> two\n");
    commit(&story, "marks");
    // What is in the folder makes no difference.
    story.write("total.rs", "solved\n");

    let pushed = story.world.push(&story.folder).await;

    assert_eq!(pushed, marks(&["other.rs", "rest.rs", "total.rs"]));
    for file in ["total.rs", "other.rs", "rest.rs"] {
        story.write(file, "solved\n");
    }
    commit(&story, "solved");
    story.world.push(&story.folder).await.expect("push");
}

#[tokio::test]
async fn lines_that_are_no_marks_or_that_main_has_are_pushed() {
    let text = format!("1\n2\n3\n4\n{HALF}");
    let story = Story::with_files(&[("docs.md", &text), ("moved.md", &text)]).await;
    story.write("docs.md", format!("More\n{text}"));
    story.git(&["mv", "moved.md", "new.md"]);
    story.write("new.md", format!("New\n{text}"));
    let no_marks = "Title\n=======\n<<<<<<<\n >>>>>>> a\n<<<<<<<< a\n>>>>>>>a\n";
    story.write("total.rs", no_marks);
    commit(&story, "docs");
    // It is gone from main later, but this branch didn't bring it.
    story.main_moves(&[("docs.md", "short\n")], &[]).await;

    story.world.push(&story.folder).await.expect("push");
}

#[tokio::test]
async fn more_marks_than_main_has_are_not_pushed() {
    let story = Story::with_files(&[("docs.md", HALF)]).await;
    story.write("docs.md", format!("{HALF}{HALF}"));
    commit(&story, "more");

    assert_eq!(story.world.push(&story.folder).await, marks(&["docs.md"]));
}

/// Nobody can compare with it then, so every mark counts.
#[tokio::test]
async fn marks_are_found_without_the_main_branch_that_we_know() {
    let story = Story::new().await;
    story.write("total.rs", HALF);
    commit(&story, "marks");
    let rename = ["branch", "--move", "main", "trunk"];
    story.world.git_in("remote", &rename);

    assert_eq!(story.world.push(&story.folder).await, marks(&["total.rs"]));
}
