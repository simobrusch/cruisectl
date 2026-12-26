//! The program vanishes while a merge is forgotten.

use std::fs;

use super::{ALL, FILES, LEAST, MOST, SOME, in_conflict, stops};
use crate::git::tests::finish::{agent_merges, merged_by};
use crate::git::tests::story::Story;
use crate::git::tests::world::has_sandbox;
use crate::git::{GitError, Refused};

/// An undo is short.
const FEW: usize = 3;

/// The user has taken back their commit, and someone has written to a file that
/// was moved away.
async fn forget_with_stops(each: usize) {
    let mut story = Story::with_files(&FILES).await;
    let start = story.head();
    let (ours, _) = in_conflict(&story, &start, 0).await;
    story.git(&["reset", "--quiet", "HEAD~1"]);
    story.write("a.rs", "solved\n");
    let late = story.path(".git/cruisectl-files/old/b.rs");
    fs::create_dir_all(late.parent().expect("folder")).expect("folder");
    fs::write(late, "late\n").expect("write");
    let (head, open) = (story.head(), story.still_open().await);
    let saved = story.world.save();
    for after in (0..MOST).step_by(each) {
        story.rewind(&saved).await;

        let work = async |story: &Story| story.forget(Some(&open)).await;
        let was_stopped = stops(&mut story, after, work).await;

        // Late work is a new file by now, so it can ask again.
        if story.forget(Some(&open)).await.is_err() {
            let open = story.still_open().await;
            story.forget(Some(&open)).await.expect("forget");
        }
        let folders = &story.world.folders;
        assert_eq!(folders.half_merge(&story.folder).await, Ok(None));
        assert_eq!(story.head(), head, "{after}");
        assert_eq!(story.read("a.rs").as_deref(), Some("solved\n"));
        assert_eq!(story.read("b.rs").as_deref(), Some("main 0\n"));
        let late = story.read("b.rs.cruisectl-1");
        assert_eq!(late.as_deref(), Some("late\n"), "{after}");
        assert_eq!(story.read("b.rs.cruisectl-2"), None, "{after}");
        let contains = format!("--contains={ours}");
        assert_ne!(story.git(&["for-each-ref", &contains]), "", "{after}");
        assert!(!story.path(".git/cruisectl-files").exists(), "{after}");
        if !was_stopped {
            assert!(after > LEAST, "{after}");
            return;
        }
    }
    panic!("it never came to its end");
}

#[tokio::test]
async fn a_crash_while_a_merge_is_forgotten_loses_nothing() {
    forget_with_stops(SOME).await;
}

#[tokio::test]
#[ignore = "takes long, see `just crashes`"]
async fn no_crash_while_a_merge_is_forgotten_loses_anything() {
    forget_with_stops(ALL).await;
}

/// Someone else has ended the merge, and an undo of that is cut off. The branch
/// can have all of main then, while the files are the old ones.
async fn forget_a_cut_off_undo(by_agent: bool, each: usize) {
    let mut story = Story::with_files(&FILES).await;
    if by_agent && !has_sandbox(&story.world.git) {
        return;
    }
    let start = story.head();
    let (ours, main) = in_conflict(&story, &start, 0).await;
    story.write("a.rs", "ours 0\nmain 0\n");
    if by_agent {
        let agent = story.world.prepare(&story.folder).await;
        agent_merges(&story, &agent, &main);
    } else {
        merged_by(|words| story.git(words), &main);
    }
    let saved = story.world.save();
    let mut asked = 0;
    for after in (0..MOST).step_by(each) {
        story.rewind(&saved).await;

        let was_stopped = stops(&mut story, after, async |story| story.undo().await).await;

        let folders = &story.world.folders;
        let half = folders.half_merge(&story.folder).await.expect("look");
        if half.is_some() {
            match story.forget(None).await {
                Err(GitError::Refused(Refused::StillOpen(open))) => {
                    assert!(!open.lacking.is_empty(), "{after}");
                    asked += 1;
                }
                forgotten => {
                    assert!(forgotten.is_ok(), "{after}: {forgotten:?}");
                    story.try_commit(&ours).await.expect("commit");
                    let text = story.git(&["show", "HEAD:b.rs"]);
                    assert_eq!(text, "main 0", "taken back, {after}");
                    assert_eq!(
                        story.git(&["show", "HEAD:a.rs"]),
                        "ours 0\nmain 0",
                        "{after}"
                    );
                }
            }
        }
        if !was_stopped {
            assert_eq!((half, story.head()), (None, ours));
            assert!(asked > 0, "some stops are between two files");
            return;
        }
    }
    panic!("it never came to its end");
}

#[tokio::test]
async fn a_cut_off_undo_is_not_forgotten_unasked() {
    forget_a_cut_off_undo(false, FEW).await;
    forget_a_cut_off_undo(true, FEW).await;
}

#[tokio::test]
#[ignore = "takes long, see `just crashes`"]
async fn no_cut_off_undo_is_forgotten_unasked() {
    forget_a_cut_off_undo(false, ALL).await;
    forget_a_cut_off_undo(true, ALL).await;
}
