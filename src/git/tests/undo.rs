//! Nothing is undone before it is kept elsewhere.

use std::fs;
use std::path::PathBuf;

use super::finish::in_conflict;
use super::story::Story;
use super::world::has_sandbox;
use crate::git::{Agreed, Commit, GitError, Kept, MainMerged, Refused};

/// A half merge with `total.rs` in conflict.
pub async fn half() -> (Story, Commit) {
    let story = Story::with_files(&[("old.rs", "old\n")]).await;
    story.write("total.rs", "ours\n");
    let ours = story.commit(&story.start).await;
    let files = [("total.rs", "theirs\n"), ("added.rs", "added\n")];
    let main = story.main_moves(&files, &["old.rs"]).await;
    let merged = story.merge(&ours, &main).await;
    let is_half = matches!(merged, Ok(MainMerged::Conflict { .. }));
    assert!(is_half, "{merged:?}");
    (story, ours)
}

#[tokio::test]
async fn nothing_is_undone_without_a_rescue() {
    let (story, ours) = half().await;
    story.write("total.rs", "hours of work\n");
    story.write("new.rs", "also work\n");
    story.write(".env", "X=1\n");
    story.write("run.log", "ignored\n");
    let before = story.tree().await;

    let undone = story.undo().await.expect("undone");

    assert_eq!(undone.to, ours);
    assert_eq!(story.head(), ours);
    assert_eq!(story.read("total.rs").as_deref(), Some("ours\n"));
    assert_eq!(story.read("old.rs").as_deref(), Some("old\n"));
    assert_eq!((story.read("added.rs"), story.read("new.rs")), (None, None));
    assert_eq!(story.status(), "?? .env", "it was never in the commit");
    assert_eq!(story.read("run.log").as_deref(), Some("ignored\n"));
    let kept = undone.kept.expect("kept");
    assert_eq!(story.tree_of(&kept), before);
    let work = story.git(&["show", &format!("{kept}:total.rs")]);
    assert_eq!(work, "hours of work");
    let names = story.git(&["for-each-ref", "--format=%(objectname)", "refs/agent"]);
    assert_eq!(names, kept.to_string());
    assert_eq!(undone.left_out, [PathBuf::from(".env")]);

    // The user is asked before that goes with the work folder.
    fs::remove_file(story.path(".env")).expect("delete");
    fs::remove_file(story.path("run.log")).expect("delete");
    story.world.push(&story.folder).await.expect("push");
    let agreed = Agreed::default();
    let removed = story.world.folders.remove(&story.folder, &agreed, None);
    let Err(Kept::Forgotten(forgotten)) = removed.await else {
        panic!("should ask");
    };
    assert!(forgotten.ids().any(|id| *id == kept));
}

#[tokio::test]
async fn open_changes_are_kept_without_touching_them() {
    let story = Story::new().await;
    let folders = &story.world.folders;
    let nothing = folders.keep_open_changes(&story.folder).await;
    assert_eq!(nothing.expect("should keep").commit, None);
    story.write("total.rs", "staged\n");
    story.git(&["add", "total.rs"]);
    story.write("total.rs", "later\n");
    story.write("new.rs", "new\n");
    // It has to work for somebody without a name too.
    story.world.write("home/settings", "");
    let status = story.status();

    let kept = folders.keep_open_changes(&story.folder).await;

    let kept = kept.expect("should keep").commit.expect("a commit");
    assert_eq!(story.status(), status);
    assert_eq!(story.head(), story.start);
    let show = |name: String| story.git(&["show", &name]);
    assert_eq!(show(format!("{kept}:total.rs")), "later");
    assert_eq!(show(format!("{kept}:new.rs")), "new");
    assert_eq!(show(format!("{kept}^2:total.rs")), "staged");
    let again = folders.keep_open_changes(&story.folder).await;
    let again = again.expect("should keep").commit;
    assert_eq!(again, Some(kept), "the same work is kept once");
}

#[tokio::test]
async fn without_a_half_merge_nothing_is_undone() {
    let story = Story::new().await;
    story.write("total.rs", "work\n");

    assert_eq!(story.undo().await, None);

    assert_eq!(story.read("total.rs").as_deref(), Some("work\n"));
}

/// The agent committed what it did in the half merge.
#[tokio::test]
async fn commits_in_a_half_merge_are_kept_and_do_not_come_back() {
    let (story, ours) = half().await;
    if !has_sandbox(&story.world.git) {
        return;
    }
    for is_taken_over in [false, true] {
        let agent = story.world.prepare(&story.folder).await;
        story.write("total.rs", format!("solved {is_taken_over}\n"));
        story.world.agent_git(&agent, &["add", "total.rs"]);
        let words = ["commit", "--quiet", "-m", "solved"];
        story.world.agent_git(&agent, &words);
        let theirs = story.world.agent_git(&agent, &["rev-parse", "HEAD"]);
        if is_taken_over {
            story.tree().await;
            assert_eq!(story.head().as_str(), theirs);
        }

        let undone = story.undo().await.expect("undone");

        assert_eq!((&undone.to, &story.head()), (&ours, &ours));
        assert_eq!(story.status(), "");
        let kept = undone.kept.expect("kept").to_string();
        let work = story.git(&["show", &format!("{kept}:total.rs")]);
        assert_eq!(work, format!("solved {is_taken_over}"));
        if is_taken_over {
            story.git(&["merge-base", "--is-ancestor", &theirs, &kept]);
        }
        let folders = &story.world.folders;
        assert!(!folders.old_agents().await.expect("old").is_empty());
        let none = story.try_commit(&ours).await.expect("commit");
        assert_eq!(none.commit, None, "it doesn't come back");
        let main = folders.store().tip("main").await.expect("tip");
        let again = story.merge(&ours, &main.expect("main")).await;
        assert!(again.is_ok(), "{again:?}");
    }
}

#[tokio::test]
async fn a_file_that_main_deleted_and_the_agent_ignores_is_kept() {
    let (story, _) = half().await;
    // Main has deleted `old.rs`, and the agent ignores a new one.
    story.write(".gitignore", "target\n*.log\nold.rs\n");
    story.write("old.rs", "another\n");

    let undone = story.world.folders.undo_merge(&story.folder).await;

    // Git knew it before the merge, so it counts as a change and is kept.
    let kept = undone.expect("undo").expect("undone").kept.expect("kept");
    let work = story.git(&["show", &format!("{kept}:old.rs")]);
    assert_eq!(work, "another");
    assert_eq!(story.read("old.rs").as_deref(), Some("old\n"));
}

#[tokio::test]
async fn a_folder_of_ignored_files_in_the_way_stops_the_undo() {
    let (story, ours) = half().await;
    story.write("old.rs/run.log", "mine\n");

    let undone = story.world.folders.undo_merge(&story.folder).await;

    let way: Vec<PathBuf> = vec!["old.rs/run.log".into()];
    assert_eq!(undone, Err(GitError::Refused(Refused::InTheWay(way))));
    assert_eq!(story.read("old.rs/run.log").as_deref(), Some("mine\n"));
    let half = story.world.folders.half_merge(&story.folder).await;
    assert_eq!(half.expect("look").expect("still there").ours, ours);
}

#[tokio::test]
async fn what_the_user_staged_is_kept_too() {
    let (story, ours) = half().await;
    story.write("total.rs", "staged\n");
    story.git(&["add", "total.rs"]);
    story.write("total.rs", "later\n");

    let undone = story.undo().await.expect("undone");

    let kept = undone.kept.expect("kept");
    assert_eq!(
        story.git(&["show", &format!("{kept}^2:total.rs")]),
        "staged"
    );
    assert_eq!(story.git(&["show", &format!("{kept}:total.rs")]), "later");
    assert_eq!(story.status(), "");
    assert_eq!(story.head(), ours);
}

/// Then others may have them already.
/// The connection was lost, so nobody knows whether the remote has them.
#[tokio::test]
async fn commits_that_may_be_pushed_are_not_undone() {
    let (story, _) = half().await;
    story.write("total.rs", "solved\n");
    story.git(&["commit", "--quiet", "--all", "-m", "solved"]);
    let commit = story.head();
    let note = format!("refs/agent/sent/{commit}");
    story.git(&["update-ref", &note, commit.as_str()]);

    let undone = story.world.folders.undo_merge(&story.folder).await;

    assert_eq!(undone, Err(GitError::Refused(Refused::Pushed)));
    assert_eq!(story.head(), commit);
    assert!(story.git(&["for-each-ref"]).contains(&note));
}

/// What only we have kept was never at the remote.
#[tokio::test]
async fn nothing_that_is_kept_gets_into_the_store() {
    let (story, _) = half().await;
    story.write("more.rs", "more\n");
    let kept = story.world.folders.keep_open_changes(&story.folder).await;
    let kept = kept.expect("keep").commit.expect("a commit");
    story.write("more.rs", "and more\n");
    let undone = story.undo().await.expect("undone").kept.expect("kept");

    for commit in [kept, undone] {
        let object = format!("{commit}^{{commit}}");
        let call = story
            .world
            .folders
            .store()
            .call(["cat-file", "-e", &object]);
        let answer = story.world.git.answer(&call).await.expect("ask");
        assert_ne!(answer.code, Some(0));
        story.git(&["cat-file", "-e", &object]);
    }
}

#[tokio::test]
async fn commits_that_are_pushed_are_not_undone() {
    let (story, _) = half().await;
    story.write("total.rs", "solved\n");
    story.git(&["commit", "--quiet", "--all", "-m", "solved"]);
    let commit = story.head();
    story.push_by_hand().await;

    let undone = story.world.folders.undo_merge(&story.folder).await;

    assert_eq!(undone, Err(GitError::Refused(Refused::Pushed)));
    assert_eq!(story.head(), commit);
    assert_eq!(story.read("total.rs").as_deref(), Some("solved\n"));

    // Another commit after that changes nothing.
    story.write("more.rs", "more\n");
    story.git(&["add", "more.rs"]);
    story.git(&["commit", "--quiet", "-m", "more"]);
    let undone = story.world.folders.undo_merge(&story.folder).await;
    assert_eq!(undone, Err(GitError::Refused(Refused::Pushed)));
}

/// The user takes back their last commit first, and then the merge.
#[tokio::test]
async fn a_commit_that_was_taken_back_is_kept_by_an_undo() {
    for how in ["--soft", "--mixed"] {
        let (story, ours, _) = in_conflict().await;
        story.git(&["reset", "--quiet", how, "HEAD~1"]);

        let undone = story.undo().await.expect("undone");

        assert_eq!(undone.to, story.head());
        assert_eq!(undone.taken_back, Some(ours.clone()));
        assert_eq!(story.read("mine.rs"), None);
        let contains = format!("--contains={ours}");
        let names = story.git(&["for-each-ref", &contains]);
        assert!(!names.is_empty(), "{how}");
        assert_eq!(story.git(&["show", &format!("{ours}:mine.rs")]), "mine");
    }
}
