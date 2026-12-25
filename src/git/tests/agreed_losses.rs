//! A yes to what a merge lacks counts only for what was asked.

use std::fs;

use super::story::{Story, is_dropped, key_file};
use crate::git::{AgreedFiles, Commit, MissingChange};

fn yes_to(missing: Vec<MissingChange>) -> AgreedFiles {
    AgreedFiles {
        missing,
        ..AgreedFiles::default()
    }
}

/// Main has changed `a.rs`, but the solution has other text there.
async fn with_a_loss() -> (Story, Commit, Commit) {
    let story = Story::with_files(&[("a.rs", "one\ntwo\nthree\n")]).await;
    story.write("total.rs", "ours\n");
    let ours = story.commit(&story.start).await;
    let files = [("a.rs", "one\ntwo\nrule\nthree\n"), ("total.rs", "main\n")];
    let main = story.main_moves(&files, &[]).await;
    super::merge::conflict(story.merge(&ours, &main).await);
    story.write("total.rs", "ours\nmain\n");
    story.write("a.rs", "one\ntwo\nthree\n");
    (story, ours, main)
}

#[tokio::test]
async fn a_yes_counts_only_for_the_same_content() {
    let (story, ours, main) = with_a_loss().await;
    let agreed = yes_to(story.missing(&ours, &main).await);

    // Another loss, and then the same loss in a file with other content.
    for text in ["one\n", "one\ntwo\nthree\nfour\n"] {
        story.write("a.rs", text);
        is_dropped(story.finish_with(&ours, &main, &agreed).await, &["a.rs"]);
        assert_eq!(story.head(), ours);
    }
    story.write("a.rs", "one\ntwo\nthree\n");
    let finished = story.finish_with(&ours, &main, &agreed).await;
    finished.expect("finish");
}

/// The merge begins anew, and main has something else in the same files.
#[tokio::test]
async fn a_yes_counts_only_for_the_same_main() {
    let story = Story::new().await;
    story.write("total.rs", "ours\n");
    let ours = story.commit(&story.start).await;
    let files = [
        ("p.png", "\0one"),
        ("deploy.key", "one\n"),
        ("total.rs", "main\n"),
    ];
    let main = story.main_moves(&files, &[]).await;
    super::merge::conflict(story.merge(&ours, &main).await);
    let drop = || {
        story.write("total.rs", "ours\nmain\n");
        for name in ["p.png", "deploy.key"] {
            fs::remove_file(story.path(name)).expect("delete");
        }
    };
    drop();
    let agreed = yes_to(story.missing(&ours, &main).await);
    story.undo().await;
    let files = [("p.png", "\0two"), ("deploy.key", "two\n")];
    let main = story.main_moves(&files, &[]).await;
    super::merge::conflict(story.merge(&ours, &main).await);
    drop();

    let finished = story.finish_with(&ours, &main, &agreed).await;

    is_dropped(finished, &["deploy.key", "p.png"]);
}

/// The solution has given the file another name, too.
#[tokio::test]
async fn no_line_of_a_file_with_a_key_is_shown() {
    let text = "c = 1\na\nb\nc\nd\n";
    let story = Story::with_files(&[("conf.txt", text)]).await;
    story.write("conf.txt", text.replace("c = 1", "c = 2"));
    let ours = story.commit(&story.start).await;
    let key = key_file("PRIVATE KEY");
    let main = text.replace("c = 1\n", &format!("c = 5\n{key}"));
    let main = story.main_moves(&[("conf.txt", &main)], &[]).await;
    super::merge::conflict(story.merge(&ours, &main).await);
    fs::remove_file(story.path("conf.txt")).expect("delete");
    story.write("conf2.txt", text.replace("c = 1", "c = 2"));

    let missing = story.missing(&ours, &main).await;

    let missing = format!("{missing:?}");
    assert!(!missing.contains("PRIVATE") && !missing.contains("not a real one"));
    assert!(!missing.contains("c = 5"), "{missing}");
}
