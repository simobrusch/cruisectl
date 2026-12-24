//! Files that Git has saved in another form than they have in the folder.

use std::fs;
use std::path::PathBuf;

use super::keep::bytes_in;
use super::merge::conflict;
use super::put::right_before;
use super::story::Story;
use crate::git::{Agreed, Commit, Doubt, Doubtful, GitError, Kept, MainMerged, Refused};

const START: &str = "one\n2\n3\n4\nfive\n";

/// The rules that let Git save a text with other ends of lines.
const RULES: [&str; 2] = ["* text\n", "* text=auto\n"];

/// Someone changes the last line of `a.txt`, with an editor that writes other
/// ends of lines.
async fn with_returns(rule: &str) -> (Story, Commit) {
    let story = Story::with_files(&[(".gitattributes", rule), ("a.txt", START)]).await;
    story.write("a.txt", returns(&START.replace("five", "5")));
    let ours = story.commit(&story.start).await;
    assert_eq!(story.git(&["show", "HEAD:a.txt"]), "one\n2\n3\n4\n5");
    assert_eq!(story.status(), "");
    (story, ours)
}

fn returns(text: &str) -> String {
    text.replace('\n', "\r\n")
}

#[tokio::test]
async fn main_can_change_a_text_that_was_saved_with_other_line_ends() {
    for rule in RULES {
        let (story, mut ours) = with_returns(rule).await;
        for first in ["1", "uno"] {
            let text = START.replace("one", first);
            let main = story.main_moves(&[("a.txt", &text)], &[]).await;

            let merged = story.merge(&ours, &main).await;

            assert!(matches!(merged, Ok(MainMerged::Done(_))), "{merged:?}");
            let text = text.replace("five", "5");
            assert_eq!(story.read("a.txt"), Some(text.clone()));
            assert_eq!(story.status(), "");
            story.write("a.txt", returns(&text));
            ours = story.head();
        }
    }
}

#[tokio::test]
async fn a_conflict_can_begin_in_a_text_with_other_line_ends() {
    for rule in RULES {
        let (story, ours) = with_returns(rule).await;
        let text = START.replace("five", "V");
        let main = story.main_moves(&[("a.txt", &text)], &[]).await;

        let merged = story.merge(&ours, &main).await;

        assert_eq!(conflict(merged), [PathBuf::from("a.txt")]);
        story.write("a.txt", returns(START));
        let finished = story.finish(&ours, &main).await.expect("finish");
        assert!(finished.commit.is_some());
        assert_eq!(story.git(&["show", "HEAD:a.txt"]), START.trim_end());
    }
}

/// Between `$Id` and `$`, Git writes words of its own and saves none.
#[tokio::test]
async fn a_file_that_nobody_can_write_anew_says_what_helps() {
    let old = "$Id$\none\n2\n3\nfour\n";
    let story = Story::with_files(&[(".gitattributes", "* ident\n"), ("a.id", old)]).await;
    story.write("a.id", "$Id: my own words $\none\n2\n3\n4\n");
    let doubt = Doubt {
        path: "a.id".into(),
        why: Doubtful::Converted,
    };
    let asks = story.try_commit(&story.start).await;
    assert_eq!(
        asks,
        Err(GitError::Refused(Refused::Doubts(vec![doubt.clone()])))
    );
    let folders = &story.world.folders;
    let agreed = [doubt.path];
    let committed = folders.commit_all(&story.folder, &story.start, "work", &agreed);
    let ours = committed.await.expect("commit").commit.expect("a commit");
    let main = story
        .main_moves(&[("a.id", &old.replace("one", "1"))], &[])
        .await;

    for _ in 0..2 {
        let merged = story.merge(&ours, &main).await;
        let why = Refused::NotAsSaved(vec!["a.id".into()]);
        assert_eq!(merged, Err(GitError::Refused(why)));
    }

    // As the message says.
    fs::remove_file(story.path("a.id")).expect("delete");
    story.git(&["checkout", "--", "a.id"]);
    let mut ours = ours;
    for (main, first) in [(Some(main), "1"), (None, "uno")] {
        let main = match main {
            Some(main) => main,
            None => {
                let text = old.replace("one", first);
                story.main_moves(&[("a.id", &text)], &[]).await
            }
        };
        let merged = story.merge(&ours, &main).await;
        assert!(matches!(merged, Ok(MainMerged::Done(_))), "{merged:?}");
        let text = story.read("a.id").expect("a.id");
        assert!(text.ends_with(&format!("$\n{first}\n2\n3\n4\n")), "{text}");
        ours = story.head();
    }
}

/// Whoever deletes files after that has to know what is nowhere else.
#[tokio::test]
async fn what_is_kept_in_another_form_is_named() {
    let rules = "*.txt text\n*.id ident\n";
    let files = [
        (".gitattributes", rules),
        ("a.txt", START),
        ("a.id", "$Id$\n"),
        ("same.txt", START),
    ];
    let story = Story::with_files(&files).await;
    story.write("a.txt", returns(START));
    story.write("a.id", "$Id: my own words $\n");
    let folders = &story.world.folders;
    for has_more in [false, true] {
        if has_more {
            story.write("new.txt", "new\r\n");
        }

        let kept = folders.keep_open_changes(&story.folder).await;

        let kept = kept.expect("should keep");
        assert_eq!(kept.commit.is_some(), has_more);
        assert_eq!(kept.converted, ["a.id", "a.txt"].map(PathBuf::from));
    }
}

#[tokio::test]
async fn other_repos_in_the_folder_are_named() {
    let story = Story::new().await;
    for folder in ["nest", "target/deep"] {
        story.git(&["init", "--quiet", folder]);
        story.write(format!("{folder}/work.rs"), "work\n");
    }
    let repos = ["nest", "target/deep"].map(PathBuf::from);
    let folders = &story.world.folders;

    let nothing = story.try_commit(&story.start).await.expect("commit");
    assert_eq!((nothing.commit, &nothing.left_out[..]), (None, &repos[..]));
    let kept = folders.keep_open_changes(&story.folder).await;
    let kept = kept.expect("should keep");
    assert_eq!((kept.commit, &kept.left_out[..]), (None, &repos[..]));

    story.write("total.rs", "ours\n");
    let ours = story.commit(&story.start).await;
    let main = story.main_moves(&[("total.rs", "main\n")], &[]).await;
    conflict(story.merge(&ours, &main).await);
    let undone = story.undo().await.expect("undone");
    assert_eq!(undone.left_out, repos);
    assert_eq!(story.read("nest/work.rs").as_deref(), Some("work\n"));
}

/// The names of all commits that only keep something.
fn kept(story: &Story) -> Vec<Commit> {
    let format = "--format=%(objectname)";
    let ids = story.git(&["for-each-ref", format, "refs/agent/kept"]);
    ids.lines().filter_map(Commit::parse).collect()
}

/// Git takes each return away here, also far before a zero.
#[tokio::test]
async fn a_file_with_a_late_zero_is_no_text() {
    let rules = (".gitattributes", "* text\n");
    let story = Story::with_files(&[rules, ("a.pdf", "old\n")]).await;
    let bytes = format!("%PDF\r\n{}\0\r\nend\n", "x".repeat(9000));
    story.write("a.pdf", &bytes);
    let doubt = Doubt {
        path: "a.pdf".into(),
        why: Doubtful::Converted,
    };

    let asks = story.try_commit(&story.start).await;

    let agreed = [doubt.path.clone()];
    assert_eq!(asks, Err(GitError::Refused(Refused::Doubts(vec![doubt]))));
    let folders = &story.world.folders;
    let committed = folders.commit_all(&story.folder, &story.start, "work", &agreed);
    let ours = committed.await.expect("commit").commit.expect("a commit");
    let main = story.main_moves(&[("a.pdf", "main\n")], &[]).await;
    let merged = story.merge(&ours, &main).await;
    let why = Refused::NotAsSaved(agreed.to_vec());
    assert_eq!(merged, Err(GitError::Refused(why)));
    assert_eq!(story.read("a.pdf"), Some(bytes));
}

/// Without a zero, we take this file for a text, and that is wrong.
#[tokio::test]
async fn a_merge_keeps_the_bytes_that_it_replaces() {
    let rules = (".gitattributes", "* text\n");
    let story = Story::with_files(&[rules, ("a.dat", "old\n")]).await;
    let bytes = "\u{1}DAT\r\n\u{2}\n\r\n";
    story.write("a.dat", bytes);
    let ours = story.commit(&story.start).await;
    let main = story.main_moves(&[("a.dat", "main\n")], &[]).await;

    conflict(story.merge(&ours, &main).await);

    let commits = kept(&story);
    assert_eq!(commits.len(), 1);
    assert_eq!(bytes_in(&story, &commits[0], "a.dat"), bytes.as_bytes());
    assert_ne!(story.read("a.dat").as_deref(), Some(bytes));
}

#[tokio::test]
async fn a_text_that_is_as_git_writes_it_needs_no_keeping() {
    let rules = (".gitattributes", "* text eol=crlf\n");
    let story = Story::with_files(&[rules, ("a.txt", START)]).await;
    assert_eq!(story.read("a.txt"), Some(returns(START)));
    let main = story.main_moves(&[("a.txt", "main\n")], &[]).await;

    let merged = story.merge(&story.start, &main).await;

    assert!(matches!(merged, Ok(MainMerged::Done(_))), "{merged:?}");
    assert_eq!(story.read("a.txt").as_deref(), Some("main\r\n"));
    assert_eq!(kept(&story), []);
}

/// No rule covers this file, so Git would save the other ends.
#[tokio::test]
async fn other_line_ends_that_come_late_stop_the_merge() {
    let mut story = Story::with_files(&[("a.txt", "one\ntwo\n")]).await;
    let main = story.main_moves(&[("a.txt", "main\n")], &[]).await;
    let write = "printf 'one\\r\\ntwo\\r\\n' > a.txt";
    right_before(&mut story, " checkout-index ", write).await;

    let merged = story.merge(&story.start, &main).await;

    let why = Refused::Touched(vec!["a.txt".into()]);
    assert_eq!(merged, Err(GitError::Refused(why)));
    assert_eq!(story.read("a.txt").as_deref(), Some("one\r\ntwo\r\n"));
}

/// Another file changes while the bytes of the first one are kept.
#[tokio::test]
async fn work_that_comes_while_bytes_are_kept_stops_the_merge() {
    for (words, script, file, text) in [
        (
            " cat-file --batch ",
            "echo mine > total.rs",
            "total.rs",
            Some("mine\n"),
        ),
        (" cat-file --batch ", "rm total.rs", "total.rs", None),
        (
            " --no-assume-unchanged ",
            "echo mine > total.rs",
            "total.rs",
            Some("mine\n"),
        ),
        (
            " --no-assume-unchanged ",
            "echo mine > a.txt",
            "a.txt",
            Some("mine\n"),
        ),
    ] {
        let (mut story, ours) = with_returns(RULES[0]).await;
        let main = [("a.txt", "main\n"), ("total.rs", "main\n")];
        let main = story.main_moves(&main, &[]).await;
        right_before(&mut story, words, script).await;

        let merged = story.merge(&ours, &main).await;

        let why = Refused::Touched(vec![file.into()]);
        assert_eq!(merged, Err(GitError::Refused(why)), "{words}{script}");
        assert_eq!(story.read(file).as_deref(), text, "{words}{script}");
        let half = story.world.folders.half_merge(&story.folder).await;
        assert_eq!(half, Ok(None));
    }
}

/// Git remembers how big a file was, and we have written another one.
#[tokio::test]
async fn nothing_looks_changed_after_an_undo() {
    let (story, ours) = with_returns(RULES[0]).await;
    let text = START.replace("five", "V");
    let main = story.main_moves(&[("a.txt", &text)], &[]).await;
    conflict(story.merge(&ours, &main).await);

    story.undo().await.expect("undone");

    assert_eq!(story.read("a.txt"), Some(START.replace("five", "5")));
    assert_eq!(story.status(), "");
    story.world.push(&story.folder).await.expect("push");
    let folders = &story.world.folders;
    let mut agreed = Agreed::default();
    let asks = folders.remove(&story.folder, &agreed, None).await;
    // Only about what was kept, not about a changed file.
    let Err(Kept::Forgotten(forgotten)) = asks else {
        panic!("{asks:?}");
    };
    agreed.forgotten = forgotten.ids().cloned().collect();
    let removed = folders.remove(&story.folder, &agreed, None).await;
    removed.expect("removed");
}

/// Solved with the text from before, but with the ends that Git gives it.
#[tokio::test]
async fn nothing_looks_changed_after_a_merge_that_keeps_ours() {
    let (story, ours) = with_returns(RULES[0]).await;
    let text = START.replace("five", "V");
    let main = story.main_moves(&[("a.txt", &text)], &[]).await;
    conflict(story.merge(&ours, &main).await);
    story.write("a.txt", START.replace("five", "5"));

    let folders = &story.world.folders;
    let agreed = ["a.txt".into()];
    let finished = folders.finish_merge(&story.folder, &ours, &main, &agreed);
    finished.await.expect("finish");

    assert_eq!(story.status(), "");
}
