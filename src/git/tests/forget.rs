//! The user has sorted out a merge by hand, and says so.

use std::fs;
use std::path::PathBuf;

use super::finish::{ALL_OF_MAIN, agent_merges, in_conflict};
use super::late::cut_off_without;
use super::story::{Story, files_of, has_marks, names_of};
use super::unchecked::{throw_away, works_again};
use super::world::has_sandbox;
use crate::git::{Commit, GitError, MainMerged, Refused};

fn paths(files: &[&str]) -> Vec<PathBuf> {
    files.iter().map(PathBuf::from).collect()
}

/// Everything works again after that, and nothing has to be deleted by hand.
#[tokio::test]
async fn a_merge_that_the_user_threw_away_can_be_forgotten() {
    let steps: [fn(&Story); 2] = [
        |story| {
            story.git(&["commit", "--quiet", "--amend", "-m", "other words"]);
        },
        |story| {
            story.write("more.rs", "more\n");
            story.git(&["add", "more.rs"]);
            story.git(&["commit", "--quiet", "-m", "more"]);
        },
    ];
    for step in steps {
        let (story, _, main) = in_conflict().await;
        throw_away(&story);
        step(&story);
        story.push_by_hand().await;
        let waits = Err(GitError::Refused(Refused::MergeWaits));
        assert_eq!(story.world.push(&story.folder).await, waits);
        let (head, status) = (story.head(), story.status());

        let open = story.still_open().await;

        assert_eq!((open.marks.len(), &open.tip), (0, &head));
        assert_eq!(files_of(&open.lacking), paths(&ALL_OF_MAIN));
        let forgotten = story.forget(Some(&open)).await.expect("forget");
        assert!(forgotten.is_some());
        assert_eq!((story.head(), story.status()), (head, status));
        works_again(&story, &main).await;
    }
}

#[tokio::test]
async fn it_asks_again_if_a_file_has_changed_since() {
    let (story, ours, _) = in_conflict().await;
    let open = story.still_open().await;
    assert_eq!(names_of(&open.marks), paths(&["total.rs"]));
    assert_eq!(files_of(&open.lacking), paths(&ALL_OF_MAIN));
    let text = Refused::StillOpen(open.clone()).to_string();
    assert!(text.contains("marks of a conflict in total.rs."), "{text}");
    assert!(text.contains("in added.rs, deploy.key, kept.log and 3 more."));
    story.write("total.rs", "ours\ntheirs\n");

    let again = story.forget(Some(&open)).await;

    let now = story.still_open().await;
    assert_eq!(names_of(&now.marks), paths(&[]));
    assert_eq!(
        again,
        Err(GitError::Refused(Refused::StillOpen(now.clone())))
    );
    let status = story.status();
    story.forget(Some(&now)).await.expect("forget");
    assert_eq!((story.head(), story.status()), (ours, status));
    assert_eq!(story.read("total.rs").as_deref(), Some("ours\ntheirs\n"));
    assert_eq!(story.read("added.rs").as_deref(), Some("added\n"));
}

/// Otherwise nobody would know of them when the note is gone.
#[tokio::test]
async fn marks_on_the_branch_are_named_and_still_not_pushed() {
    let (story, _, _) = in_conflict().await;
    story.git(&["commit", "--quiet", "--all", "-m", "all"]);
    story.write("total.rs", "solved\n");
    let open = story.still_open().await;
    assert_eq!(names_of(&open.marks), paths(&["total.rs"]));
    assert_eq!(
        files_of(&open.lacking),
        paths(&["added.rs", "deploy.key", "kept.log", "total.rs"])
    );
    story.forget(Some(&open)).await.expect("forget");

    let pushed = story.world.push(&story.folder).await;

    has_marks(pushed, &["total.rs"]);
}

#[tokio::test]
async fn a_merge_that_the_user_has_made_well_is_forgotten_at_once() {
    let (story, _, main) = in_conflict().await;
    throw_away(&story);
    story.git(&["commit", "--quiet", "--amend", "-m", "other words"]);
    let words = ["merge", "--quiet", "--no-commit", main.as_str()];
    let merged = story.world.try_git(story.folder.path(), &words);
    assert!(!merged.status.success(), "it is in conflict");
    story.write("total.rs", "ours\ntheirs\n");
    story.git(&["commit", "--quiet", "--all", "-m", "by hand"]);
    let head = story.head();

    let forgotten = story.forget(None).await.expect("forget");

    assert!(forgotten.expect("one was open").taken_back.is_some());
    assert_eq!(story.world.push(&story.folder).await, Ok(head));
}

#[tokio::test]
async fn a_commit_that_was_taken_back_is_kept() {
    for how in ["--soft", "--mixed", "--hard"] {
        let (story, ours, _) = in_conflict().await;
        story.git(&["reset", "--quiet", how, "HEAD~1"]);
        let open = story.still_open().await;

        let forgotten = story.forget(Some(&open)).await.expect("forget");

        let forgotten = forgotten.expect("one was open");
        assert_eq!(forgotten.taken_back, Some(ours.clone()), "{how}");
        let contains = format!("--contains={ours}");
        let names = story.git(&["for-each-ref", "--format=%(refname)", &contains]);
        assert_eq!(names, format!("refs/agent/kept/{ours}"));
    }
}

#[tokio::test]
async fn without_a_merge_there_is_nothing_to_forget() {
    let story = Story::new().await;
    story.write("total.rs", "work\n");

    assert_eq!(story.forget(None).await, Ok(None));

    assert_eq!(story.read("total.rs").as_deref(), Some("work\n"));
}

/// The next commit would delete a file that only we have moved away.
#[tokio::test]
async fn a_file_that_a_crash_has_taken_away_comes_back() {
    let mut story = Story::new().await;
    cut_off_without(&mut story, "total.rs").await;

    let open = story.still_open().await;
    let forgotten = story.forget(Some(&open)).await.expect("forget");

    assert_eq!(forgotten.expect("one was open").rescued, paths(&[]));
    assert_eq!(story.read("total.rs").as_deref(), Some("one\n"));
    assert_eq!(story.status(), "");
    assert!(!story.path(".git/cruisectl-files").exists());
}

/// But not if the user has deleted it since.
#[tokio::test]
async fn a_file_that_the_branch_no_longer_has_stays_away() {
    let mut story = Story::new().await;
    cut_off_without(&mut story, "total.rs").await;
    story.git(&["commit", "--quiet", "--all", "-m", "deleted"]);

    let open = story.still_open().await;
    let forgotten = story.forget(Some(&open)).await.expect("forget");

    assert_eq!(forgotten.expect("one was open").rescued, paths(&[]));
    assert_eq!(story.read("total.rs"), None);
}

/// Its commits would come later, and then nobody would look at them.
#[tokio::test]
async fn commits_of_the_agent_are_looked_at_too() {
    let (story, _, main) = in_conflict().await;
    if !has_sandbox(&story.world.git) {
        return;
    }
    let agent = story.world.prepare(&story.folder).await;
    let theirs = agent_merges(&story, &agent, &main);
    story.write("total.rs", "solved\n");

    let open = story.still_open().await;

    assert_eq!((open.tip, story.head()), (theirs.clone(), theirs));
    assert_eq!(names_of(&open.marks), paths(&["total.rs"]));
}

/// Main came in without a conflict, but the program was stopped right before it
/// could drop its note, which says this.
async fn with_a_note(state: &str) -> (Story, Commit, Commit) {
    let story = Story::new().await;
    let main = story.main_moves(&[("total.rs", "main\n")], &[]).await;
    story.merge(&story.start, &main).await.expect("merge");
    let tree = story.tree_of(&story.head());
    let note = format!("{state} {} {main} {tree} -\0", story.start);
    story.write(".git/cruisectl-merge", note);
    let start = story.start.clone();
    (story, start, main)
}

#[tokio::test]
async fn a_note_goes_by_itself_only_if_nothing_is_left_to_do() {
    let (story, ..) = with_a_note("begun").await;
    let folders = &story.world.folders;
    assert_eq!(folders.half_merge(&story.folder).await, Ok(None));
    assert!(!story.path(".git/cruisectl-merge").exists());

    // The files are back, but the branch isn't.
    let (story, ours, _) = with_a_note("undoing").await;
    story.write("total.rs", "one\n");
    story.undo().await.expect("undone");
    assert_eq!((story.head(), story.status()), (ours, String::new()));

    let (story, ours, main) = with_a_note("begun").await;
    story.write(".git/cruisectl-files/old/total.rs", "late\n");
    let merged = story.merge(&ours, &main).await;
    assert_eq!(merged, Err(GitError::Refused(Refused::MergeWaits)));
    let finished = story.finish(&ours, &main).await.expect("finish");
    assert_eq!(finished.rescued, paths(&["total.rs.cruisectl-1"]));
    let late = story.read("total.rs.cruisectl-1");
    assert_eq!(late.as_deref(), Some("late\n"));
    let again = story.merge(&story.head(), &main).await;
    assert_eq!(again, Ok(MainMerged::Nothing));
}

#[tokio::test]
async fn late_work_is_put_next_to_the_file() {
    let (story, _, _) = in_conflict().await;
    story.write(".git/cruisectl-files/old/total.rs", "late\n");
    let link = story.path(".git/cruisectl-files/old/link");
    std::os::unix::fs::symlink("/nowhere", link).expect("link");
    let open = story.still_open().await;

    let forgotten = story.forget(Some(&open)).await.expect("forget");

    let rescued = forgotten.expect("one was open").rescued;
    let names = ["link.cruisectl-1", "total.rs.cruisectl-1"];
    assert_eq!(rescued, paths(&names));
    assert_eq!(story.read(names[1]).as_deref(), Some("late\n"));
    let target = fs::read_link(story.path(names[0])).expect("a link");
    assert_eq!(target, PathBuf::from("/nowhere"));
}
