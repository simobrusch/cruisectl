//! Someone has a file open and writes to it after it was moved away.

use std::cell::Cell;
use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use super::finish::in_conflict;
use super::merge::conflict;
use super::story::Story;
use crate::git::stops::{run_until, watch};
use crate::git::{Doubt, Doubtful, GitError, MainMerged, Refused};

const OLD: &str = ".git/cruisectl-files/old";

/// Writes to the file that was moved away, and another program makes a new one
/// in its place, before anyone has looked.
fn write_both(story: &Story, file: &str) -> impl FnMut() + 'static {
    let (moved, here) = (story.path(OLD).join(file), story.path(file));
    let mut is_done = false;
    move || {
        if !is_done && moved.exists() && !here.exists() {
            fs::write(&moved, "late\n").expect("write");
            fs::write(&here, "new\n").expect("write");
            is_done = true;
        }
    }
}

/// Whether this text is in the folder or in a commit that is kept.
fn is_somewhere(story: &Story, text: &str) -> bool {
    let files = fs::read_dir(story.folder.path()).expect("folder");
    let mut files = files.map(|file| file.expect("entry").path());
    let is_there = files.any(|file| fs::read_to_string(file).is_ok_and(|found| found == text));
    let format = "--format=%(objectname)";
    let kept = story.git(&["for-each-ref", format, "refs/agent/kept"]);
    let is_kept = kept.lines().any(|kept| {
        let line = format!("^{}$", text.trim());
        let words = ["grep", "--quiet", "-e", &line, kept];
        let found = story.world.try_git(story.folder.path(), &words);
        found.status.success()
    });
    is_there || is_kept
}

fn is_unfinished<T: std::fmt::Debug>(result: &Result<T, GitError>) {
    let is_unfinished = matches!(result, Err(GitError::Refused(Refused::Unfinished(_))));
    assert!(is_unfinished, "{result:?}");
}

#[tokio::test]
async fn both_files_are_there_after_a_merge_was_cut_off() {
    let story = Story::new().await;
    let main = story.main_moves(&[("total.rs", "main\n")], &[]).await;
    let write = write_both(&story, "total.rs");
    is_unfinished(&watch(write, Box::pin(story.merge(&story.start, &main))).await);

    let undone = story.undo().await.expect("undone");

    assert_eq!(undone.rescued, [PathBuf::from("total.rs.cruisectl-1")]);
    assert!(is_somewhere(&story, "late\n") && is_somewhere(&story, "new\n"));
    assert_eq!(story.read("total.rs").as_deref(), Some("one\n"));
    story.merge(&story.start, &main).await.expect("merge");
}

#[tokio::test]
async fn both_files_are_there_after_an_undo_was_cut_off() {
    let (story, ours, _) = in_conflict().await;
    let write = write_both(&story, "total.rs");
    let folders = &story.world.folders;
    is_unfinished(&watch(write, Box::pin(folders.undo_merge(&story.folder))).await);

    story.undo().await.expect("undone");

    assert!(is_somewhere(&story, "late\n") && is_somewhere(&story, "new\n"));
    assert_eq!(story.head(), ours);
    assert_eq!(story.read("total.rs").as_deref(), Some("ours\n"));
}

/// The program vanishes in the middle of a merge, when this file is moved away
/// and the new one isn't there yet.
pub async fn cut_off_without(story: &mut Story, file: &str) {
    let main = story.main_moves(&[(file, "main\n")], &[]).await;
    for after in 0..600 {
        let merging = Box::pin(story.merge(&story.start, &main));
        let done = run_until(after, merging).await;
        assert!(done.is_none(), "the file was never away");
        story.world.start_again().await;
        if !story.path(file).exists() {
            return;
        }
        story.undo().await;
    }
}

#[tokio::test]
async fn both_files_are_there_after_a_crash() {
    let mut story = Story::new().await;
    cut_off_without(&mut story, "total.rs").await;
    let moved = story.path(OLD).join("total.rs");
    fs::write(moved, "late\n").expect("write");
    story.write("total.rs", "new\n");

    story.undo().await.expect("undone");

    assert!(is_somewhere(&story, "late\n") && is_somewhere(&story, "new\n"));
}

/// Writes to the old file when the merge has put the new one in its place.
fn write_later(story: &Story, file: &str, new: &str) -> impl FnMut() + 'static {
    let (moved, new) = (story.path(OLD).join(file), story.path(new));
    move || {
        if moved.exists() && new.is_file() {
            fs::write(&moved, "late\n").expect("write");
        }
    }
}

#[tokio::test]
async fn work_that_comes_after_the_last_look_is_put_next_to_the_file() {
    let story = Story::with_files(&[("total.rs.cruisectl-1", "mine\n")]).await;
    let files = [("total.rs", "main\n"), ("zoo.rs", "main\n")];
    let main = story.main_moves(&files, &[]).await;
    let write = write_later(&story, "total.rs", "total.rs");

    let merged = watch(write, Box::pin(story.merge(&story.start, &main))).await;

    assert_eq!(rescued(merged), [PathBuf::from("total.rs.cruisectl-2")]);
    assert_eq!(story.read("total.rs").as_deref(), Some("main\n"));
    let read = |name: &str| story.read(name).unwrap_or_default();
    assert_eq!(read("total.rs.cruisectl-1"), "mine\n");
    assert_eq!(read("total.rs.cruisectl-2"), "late\n");
}

fn rescued(merged: Result<MainMerged, GitError>) -> Vec<PathBuf> {
    match merged {
        Ok(MainMerged::Done(done)) => done.rescued,
        merged => panic!("{merged:?}"),
    }
}

/// Its folder is a file by now, so there is no place next to it.
#[tokio::test]
async fn work_that_has_no_place_stays_where_it_is() {
    let story = Story::new().await;
    fs::remove_dir_all(story.world.path("repo/src")).expect("delete");
    let main = story.main_moves(&[("src", "a file\n")], &[]).await;
    let write = write_later(&story, "src/tax.rs", "src");

    let merged = watch(write, Box::pin(story.merge(&story.start, &main))).await;

    let stays = Path::new(OLD).join("src/tax.rs").display().to_string();
    assert_eq!(rescued(merged), [PathBuf::from(&stays)]);
    assert_eq!(story.read(&stays).as_deref(), Some("late\n"));
    let head = story.head();
    let main = story.main_moves(&[("total.rs", "main\n")], &[]).await;
    let merged = story.merge(&head, &main).await;
    assert_eq!(rescued(merged), [PathBuf::from(&stays)], "it is said again");
    assert_eq!(story.read(&stays).as_deref(), Some("late\n"));
}

/// Git has the bytes of this file only because they were kept, so it takes some
/// steps to find that out. Work can come between any two of them.
#[tokio::test]
async fn work_that_comes_while_old_files_are_looked_at_is_not_lost() {
    let mut late = 0;
    for steps in 0..8 {
        let files = [(".gitattributes", "* text\n"), ("a.txt", "one\ntwo\n")];
        let story = Story::with_files(&files).await;
        story.write("a.txt", "one\r\ntwo\r\n");
        let main = story.main_moves(&[("a.txt", "main\n")], &[]).await;
        let (moved, here) = (story.path(OLD).join("a.txt"), story.path("a.txt"));
        let is_written = Rc::new(Cell::new(false));
        let (note, mut left) = (Rc::clone(&is_written), steps);
        let write = move || {
            if note.get() || !moved.exists() || !here.exists() {
                return;
            }
            if left == 0 {
                fs::write(&moved, "late\n").expect("write");
                note.set(true);
            }
            left -= 1;
        };

        let merged = watch(write, Box::pin(story.merge(&story.start, &main))).await;

        let rescued = rescued(merged);
        assert_eq!(rescued.is_empty(), !is_written.get(), "{steps}");
        assert!(
            !is_written.get() || is_somewhere(&story, "late\n"),
            "{steps}"
        );
        late += usize::from(is_written.get());
    }
    assert!((3..8).contains(&late), "{late}");
}

/// The program ends before it has shown the answer.
#[tokio::test]
async fn a_rescued_file_is_not_committed_unseen() {
    let mut story = Story::with_files(&[("a.txt", "one\n")]).await;
    let main = story.main_moves(&[("a.txt", "main\n")], &[]).await;
    let write = write_later(&story, "a.txt", "a.txt");
    let merged = watch(write, Box::pin(story.merge(&story.start, &main))).await;
    let names = [PathBuf::from("a.txt.cruisectl-1")];
    assert_eq!(rescued(merged), names);
    story.world.start_again().await;

    let asks = story.try_commit(&story.head()).await;

    let doubt = Doubt {
        path: names[0].clone(),
        why: Doubtful::Rescued {
            loses_filter: false,
        },
    };
    assert_eq!(asks, Err(GitError::Refused(Refused::Doubts(vec![doubt]))));
}

/// A name can only have 255 bytes, so nothing fits behind this one.
#[tokio::test]
async fn work_that_waits_is_not_replaced_by_the_next_merge() {
    let long = "x".repeat(250);
    let story = Story::with_files(&[(&long, "one\n")]).await;
    let main = story.main_moves(&[(&long, "two\n")], &[]).await;
    let write = write_later(&story, &long, &long);
    let merged = watch(write, Box::pin(story.merge(&story.start, &main))).await;
    let stays = Path::new(OLD).join(&long);
    assert_eq!(rescued(merged), std::slice::from_ref(&stays));
    let head = story.head();
    let main = story.main_moves(&[(&long, "three\n")], &[]).await;

    let merged = story.merge(&head, &main).await;

    let way = Refused::InTheWay(vec![stays.clone()]);
    assert_eq!(merged, Err(GitError::Refused(way)));
    let late = fs::read_to_string(story.path(&stays)).expect("read");
    assert_eq!(late, "late\n");
    fs::remove_file(story.path(&stays)).expect("delete");
    story.merge(&head, &main).await.expect("merge");
    assert_eq!(story.read(&long).as_deref(), Some("three\n"));
}

/// Each file is only like Git writes it, and not as Git has it.
#[tokio::test]
async fn nothing_is_put_aside_without_need() {
    let rules = (".gitattributes", "* text eol=crlf\n");
    let files = [rules, ("a.txt", "one\n"), ("b.txt", "one\n")];
    let story = Story::with_files(&files).await;
    let link = story.world.path("repo/link");
    symlink("a.txt", &link).expect("link");
    let main = story.main_moves(&[], &[]).await;
    story.merge(&story.start, &main).await.expect("merge");
    story.write("a.txt", "ours\r\n");
    let ours = story.commit(&story.head()).await;
    fs::remove_file(&link).expect("delete");
    symlink("b.txt", &link).expect("link");
    let files = [("a.txt", "main\n"), ("b.txt", "main\n")];
    let main = story.main_moves(&files, &[]).await;
    conflict(story.merge(&ours, &main).await);
    story.undo().await.expect("undone");
    conflict(story.merge(&ours, &main).await);
    story.write("a.txt", "ours\r\nmain\r\n");
    story.finish(&ours, &main).await.expect("finish");

    let names = fs::read_dir(story.folder.path()).expect("folder");
    let mut names: Vec<PathBuf> = names
        .map(|entry| entry.expect("entry").file_name().into())
        .collect();
    names.sort();
    let mut expected = [
        ".git",
        ".gitattributes",
        ".gitignore",
        "a.txt",
        "b.txt",
        "link",
        "src",
        "total.rs",
    ]
    .map(PathBuf::from);
    expected.sort();
    assert_eq!(names, expected);
    assert!(!story.path(".git/cruisectl-files").exists());
}
