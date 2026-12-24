//! The program vanishes before each Git command and each step on the disk, and
//! starts again.
//!
//! All of them take minutes, so the usual run only stops at some, and
//! `just crashes` at all.

mod forget;

use std::fs;

use super::story::Story;
use super::world::has_sandbox;
use crate::git::stops::run_until;
use crate::git::{Commit, GitError, MainMerged, Refused};

/// No operation needs more steps. If one does, the test has to know.
const MOST: usize = 600;
/// Fewer would mean that the test no longer stops at each step.
const LEAST: usize = 40;

/// Stops at every step.
const ALL: usize = 1;
/// Stops at every fifth one. Each file takes one or two steps, so some are
/// always between two files.
const MANY: usize = 5;
/// Where no files are written.
const SOME: usize = 11;

const FILES: [(&str, &str); 3] = [("a.rs", "a\n"), ("b.rs", "b\n"), ("c.rs", "c\n")];

/// Lets the program vanish right before its step number `after`, and starts it
/// again. `false` if it was done before that.
async fn stops<T>(story: &mut Story, after: usize, work: impl AsyncFnOnce(&Story) -> T) -> bool {
    let done = run_until(after, Box::pin(work(story))).await;
    story.world.start_again().await;
    done.is_none()
}

/// A commit of the agent that nobody has taken over yet. Its file is new each time,
/// because a merge asks about a file that it changes besides the conflicts.
async fn agent_works(story: &Story, after: usize, text: &str) {
    if has_sandbox(&story.world.git) {
        let agent = story.world.prepare(&story.folder).await;
        let path = format!("agent{after}.rs");
        story.write(&path, text);
        story.world.agent_git(&agent, &["add", &path]);
        let commit = ["commit", "--quiet", "-m", "by the agent"];
        story.world.agent_git(&agent, &commit);
    }
}

async fn commit_with_stops(each: usize) {
    let mut story = Story::with_files(&FILES).await;
    let mut since = story.head();
    for after in (0..MOST).step_by(each) {
        let text = format!("work {after}\n");
        agent_works(&story, after, &text).await;
        story.write("a.rs", &text);
        story.write(format!("new/{after}"), &text);

        let work = async |story: &Story| story.try_commit(&since).await;
        let was_stopped = stops(&mut story, after, work).await;

        assert_eq!(story.read("a.rs"), Some(text), "{after}");
        let tree = story.tree().await;
        let committed = story.try_commit(&since).await.expect("commit");
        let commit = committed.commit.expect("a commit");
        assert_eq!(committed.tree, tree, "{after}");
        assert_eq!(story.tree_of(&commit), tree, "{after}");
        let count = format!("{since}..{commit}");
        let count = story.git(&["rev-list", "--count", &count]);
        let expected = 1 + usize::from(has_sandbox(&story.world.git));
        assert_eq!(count, expected.to_string(), "never twice, {after}");
        assert_eq!(story.status(), "", "{after}");
        since = commit;
        if !was_stopped {
            assert!(after > LEAST, "{after}");
            return;
        }
    }
    panic!("it never came to its end");
}

#[tokio::test]
async fn a_crash_during_a_commit_loses_nothing() {
    commit_with_stops(SOME).await;
}

#[tokio::test]
#[ignore = "takes long, see `just crashes`"]
async fn no_crash_during_a_commit_loses_anything() {
    commit_with_stops(ALL).await;
}

/// What the engine does after a restart: look, clean up, merge again.
async fn merge_again(story: &Story, ours: &Commit, main: &Commit) -> MainMerged {
    let folders = &story.world.folders;
    let half = folders.half_merge(&story.folder).await.expect("look");
    if half.is_some() {
        let undone = story.undo().await.expect("undone");
        assert_eq!(undone.kept, None, "nobody has changed anything");
        assert_eq!(&story.head(), ours);
        assert_eq!(story.tree().await, story.tree_of(ours));
        assert_eq!(story.status(), "");
    }
    story.merge(ours, main).await.expect("merge")
}

async fn merge_with_stops(each: usize) {
    let mut story = Story::with_files(&FILES).await;
    let mut ours = story.head();
    let mut half = 0;
    for after in (0..MOST).step_by(each) {
        let text = format!("main {after}\n");
        let new = format!("new/{after}");
        let files = [("b.rs", text.as_str()), (&new, &text)];
        let gone: Vec<String> = story.files_in("HEAD");
        let gone = gone.iter().filter(|file| file.starts_with("new/"));
        let gone: Vec<&str> = gone.map(String::as_str).collect();
        let main = story.main_moves(&files, &gone).await;

        let work = async |story: &Story| story.merge(&ours, &main).await;
        let was_stopped = stops(&mut story, after, work).await;

        let folders = &story.world.folders;
        let is_half = folders.half_merge(&story.folder).await.expect("look");
        half += usize::from(is_half.is_some());
        let MainMerged::Done(merged) = merge_again(&story, &ours, &main).await else {
            panic!("should merge, {after}");
        };
        let commit = merged.commit.expect("a commit");
        assert_eq!(story.parents(&commit), [ours, main], "{after}");
        assert_eq!(story.read("b.rs"), Some(text), "{after}");
        assert_eq!(story.status(), "", "{after}");
        ours = commit;
        if !was_stopped {
            assert!(after > LEAST, "{after}");
            assert!(half > 0, "some stops leave a half merge");
            return;
        }
    }
    panic!("it never came to its end");
}

#[tokio::test]
async fn a_half_merge_is_undone_after_a_crash() {
    merge_with_stops(MANY).await;
}

#[tokio::test]
#[ignore = "takes long, see `just crashes`"]
async fn every_half_merge_is_undone_after_a_crash() {
    merge_with_stops(ALL).await;
}

/// The files are cut too, as after a power cut.
#[tokio::test]
async fn half_written_files_are_put_right() {
    let mut story = Story::with_files(&FILES).await;
    let ours = story.head();
    let files = [("a.rs", "main a\n"), ("b.rs", "main b\n"), ("d.rs", "d\n")];
    let main = story.main_moves(&files, &["c.rs"]).await;
    for after in 0..MOST {
        let work = async |story: &Story| story.merge(&ours, &main).await;
        assert!(
            stops(&mut story, after, work).await,
            "it never left a half merge"
        );
        let folders = &story.world.folders;
        let half = folders.half_merge(&story.folder).await.expect("look");
        let Some(half) = half else { continue };
        assert!(!half.is_ready);
        story.write("a.rs", "main");
        story.write("b.rs", "main b\n");
        fs::remove_file(story.path("c.rs")).expect("delete");
        let finished = story.finish(&ours, &main).await;
        let cut_off = GitError::Refused(Refused::MergeCutOff);
        assert_eq!(finished, Err(cut_off));

        story.undo().await.expect("undone");
        let merged = merge_again(&story, &ours, &main).await;

        assert!(matches!(merged, MainMerged::Done(_)));
        assert_eq!(story.read("a.rs").as_deref(), Some("main a\n"));
        return;
    }
}

/// Later, the branch can go back to where the merge began.
#[tokio::test]
async fn a_merge_that_is_done_leaves_no_note() {
    let mut story = Story::with_files(&FILES).await;
    let ours = story.head();
    let main = story.main_moves(&[("a.rs", "main\n")], &[]).await;
    for after in LEAST..MOST {
        let work = async |story: &Story| story.merge(&ours, &main).await;
        assert!(
            stops(&mut story, after, work).await,
            "the note was never the last"
        );
        if story.head() == ours || !story.path(".git/cruisectl-merge").exists() {
            if story.head() == ours {
                merge_again(&story, &ours, &main).await;
            }
            story.git(&["reset", "--quiet", "--hard", ours.as_str()]);
            continue;
        }

        let merged = story.merge(&ours, &main).await;

        assert!(matches!(merged, Ok(MainMerged::Done(_))), "{merged:?}");
        story.git(&["reset", "--quiet", "--hard", ours.as_str()]);
        let folders = &story.world.folders;
        assert_eq!(folders.half_merge(&story.folder).await, Ok(None));
        return;
    }
}

async fn in_conflict(story: &Story, ours: &Commit, round: usize) -> (Commit, Commit) {
    story.write("a.rs", format!("ours {round}\n"));
    let ours = story.commit(ours).await;
    let text = format!("main {round}\n");
    let main = story
        .main_moves(&[("a.rs", &text), ("b.rs", &text)], &[])
        .await;
    let merged = story.merge(&ours, &main).await;
    assert!(
        matches!(merged, Ok(MainMerged::Conflict { .. })),
        "{merged:?}"
    );
    (ours, main)
}

async fn finish_with_stops(each: usize) {
    let mut story = Story::with_files(&FILES).await;
    let mut ours = story.head();
    for after in (0..MOST).step_by(each) {
        let (since, main) = in_conflict(&story, &ours, after).await;
        let text = format!("ours {after}\nmain {after}\n");
        agent_works(&story, after, &text).await;
        story.write("a.rs", &text);

        let work = async |story: &Story| story.finish(&since, &main).await;
        let was_stopped = stops(&mut story, after, work).await;

        assert_eq!(story.read("a.rs"), Some(text), "{after}");
        let committed = story.finish(&since, &main).await.expect("finish");
        let commit = committed.commit.expect("a commit");
        assert_eq!(story.parents(&commit)[1], main, "{after}");
        assert_eq!(story.status(), "", "{after}");
        let folders = &story.world.folders;
        assert_eq!(folders.half_merge(&story.folder).await, Ok(None));
        ours = commit;
        if !was_stopped {
            assert!(after > LEAST, "{after}");
            return;
        }
    }
    panic!("it never came to its end");
}

#[tokio::test]
async fn a_crash_while_a_merge_is_finished_loses_nothing() {
    finish_with_stops(SOME).await;
}

#[tokio::test]
#[ignore = "takes long, see `just crashes`"]
async fn no_crash_while_a_merge_is_finished_loses_anything() {
    finish_with_stops(ALL).await;
}

async fn conflict_with_stops(each: usize) {
    let mut story = Story::with_files(&FILES).await;
    let ours = story.head();
    story.write("a.rs", "ours\n");
    let ours = story.commit(&ours).await;
    let files = [("a.rs", "main\n"), ("b.rs", "main\n"), ("d.rs", "d\n")];
    let main = story.main_moves(&files, &["c.rs"]).await;
    for after in (0..MOST).step_by(each) {
        let work = async |story: &Story| story.merge(&ours, &main).await;
        let was_stopped = stops(&mut story, after, work).await;

        assert_eq!(story.head(), ours, "{after}");
        let merged = merge_again(&story, &ours, &main).await;
        let MainMerged::Conflict { files, tree, .. } = merged else {
            panic!("should be in conflict, {after}");
        };
        assert_eq!(files, [std::path::PathBuf::from("a.rs")], "{after}");
        assert_eq!(story.tree().await, tree, "{after}");
        // The next round begins without it.
        story.undo().await.expect("undone");
        assert_eq!(story.read("a.rs").as_deref(), Some("ours\n"));
        if !was_stopped {
            assert!(after > LEAST, "{after}");
            return;
        }
    }
    panic!("it never came to its end");
}

#[tokio::test]
async fn a_crash_while_a_conflict_begins_loses_nothing() {
    conflict_with_stops(MANY).await;
}

#[tokio::test]
#[ignore = "takes long, see `just crashes`"]
async fn no_crash_while_a_conflict_begins_loses_anything() {
    conflict_with_stops(ALL).await;
}

/// With commits of the agent, and one of the user that is on the branch.
async fn undo_with_stops(each: usize) {
    let mut story = Story::with_files(&FILES).await;
    let ours = story.head();
    let (ours, main) = in_conflict(&story, &ours, 0).await;
    for after in (0..MOST).step_by(each) {
        let text = format!("work {after}\n");
        story.write("a.rs", "solved\n");
        story.git(&["commit", "--quiet", "--all", "-m", "solved"]);
        let tip = story.head();
        agent_works(&story, after, &text).await;
        story.write("a.rs", &text);
        story.write("new.rs", &text);

        let work = async |story: &Story| story.undo().await;
        let was_stopped = stops(&mut story, after, work).await;

        // From the first file that is back, nobody may end this merge.
        let is_begun = story.read("new.rs").as_ref() != Some(&text)
            || story.read("a.rs").as_ref() != Some(&text);
        let folders = &story.world.folders;
        let half = folders.half_merge(&story.folder).await.expect("look");
        assert!(
            !is_begun || half.is_none_or(|half| !half.is_ready),
            "{after}"
        );
        story.undo().await;
        assert_eq!(story.head(), ours, "{after}");
        assert_eq!(story.tree().await, story.tree_of(&ours), "{after}");
        assert_eq!(story.status(), "", "{after}");
        assert!(is_kept(&story, &text, &tip), "{after}");
        if !was_stopped {
            assert!(after > LEAST, "{after}");
            return;
        }
        let again = story.merge(&ours, &main).await;
        assert!(again.is_ok(), "{again:?}");
    }
    panic!("it never came to its end");
}

#[tokio::test]
async fn a_crash_during_an_undo_loses_nothing() {
    undo_with_stops(MANY).await;
}

#[tokio::test]
#[ignore = "takes long, see `just crashes`"]
async fn no_crash_during_an_undo_loses_anything() {
    undo_with_stops(ALL).await;
}

/// Whether one of the kept commits has this work and comes after `tip`.
fn is_kept(story: &Story, text: &str, tip: &Commit) -> bool {
    let words = ["for-each-ref", "--format=%(objectname)", "refs/agent/kept"];
    let kept = story.git(&words);
    let folder = story.folder.path();
    kept.lines().any(|kept| {
        let has_work = ["a.rs", "new.rs"].iter().all(|file| {
            let show = ["show", &format!("{kept}:{file}")];
            story.world.try_git(folder, &show).stdout == text.as_bytes()
        });
        let words = ["merge-base", "--is-ancestor", tip.as_str(), kept];
        has_work && story.world.try_git(folder, &words).status.success()
    })
}

/// The only copy of the right line ends is in the folder.
async fn bytes_with_stops(each: usize) {
    let bytes = "one\r\ntwo\n";
    for after in (0..MOST).step_by(each) {
        let files = [(".gitattributes", "* text\n"), ("a.txt", "one\ntwo\n")];
        let mut story = Story::with_files(&files).await;
        story.write("a.txt", bytes);
        let main = story.main_moves(&[("a.txt", "main\n")], &[]).await;
        let start = story.start.clone();

        let work = async |story: &Story| story.merge(&start, &main).await;
        let was_stopped = stops(&mut story, after, work).await;

        let commits = story.git(&["for-each-ref", "--format=%(objectname)", "refs/agent/kept"]);
        let is_kept = commits.lines().any(|kept| {
            let name = format!("{kept}:a.txt");
            let shown = story.world.try_git(story.folder.path(), &["show", &name]);
            shown.stdout == bytes.as_bytes()
        });
        let is_there = story.read("a.txt").as_deref() == Some(bytes);
        assert!(is_there || is_kept, "{after}");
        if !was_stopped {
            assert!(after > LEAST, "{after}");
            return;
        }
    }
    panic!("it never ends");
}

#[tokio::test]
async fn a_crash_while_bytes_are_kept_loses_nothing() {
    bytes_with_stops(SOME).await;
}

#[tokio::test]
#[ignore = "takes long, see `just crashes`"]
async fn no_crash_while_bytes_are_kept_loses_anything() {
    bytes_with_stops(ALL).await;
}
