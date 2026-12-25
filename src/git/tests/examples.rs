//! Marks that are only examples, and marks of another size.

use super::finish::in_conflict;
use super::merge::conflict;
use super::story::{Story, has_marks};
use crate::git::{AgreedFiles, ExampleMarks, MarkedFile};

const HALF: &str = "a\n<<<<<<< one\nb\n=======\nc\n>>>>>>> two\n";

fn examples(marked: &[MarkedFile]) -> AgreedFiles {
    let examples = marked
        .iter()
        .map(|file| file.as_examples().expect("examples"));
    AgreedFiles {
        examples: examples.collect(),
        ..AgreedFiles::default()
    }
}

#[tokio::test]
async fn an_agreement_counts_only_for_the_same_content() {
    let story = Story::new().await;
    story.write("docs.md", HALF);
    let asks = story.try_commit(&story.start).await;
    let agreed = examples(&has_marks(asks, &["docs.md"]));

    story.write("docs.md", HALF.replace("b\n", "x\n"));
    has_marks(story.commit_with(&story.start, &agreed).await, &["docs.md"]);
    story.write("docs.md", HALF);
    story.write("copy.md", HALF);
    has_marks(story.commit_with(&story.start, &agreed).await, &["copy.md"]);
    std::fs::remove_file(story.path("copy.md")).expect("delete");
    let committed = story.commit_with(&story.start, &agreed).await;

    let commit = committed.expect("commit").commit.expect("a commit");
    has_marks(story.world.push(&story.folder).await, &["docs.md"]);
    // As after a new start of the program.
    let known = &agreed.examples[0];
    let known = ExampleMarks::saved(known.path().into(), known.id().into());
    let folders = &story.world.folders;
    let pushed = folders.push(&story.folder, &commit, &[], &[known]).await;
    pushed.expect("push");
}

#[tokio::test]
async fn a_file_in_conflict_never_has_examples() {
    let (story, ours, main) = in_conflict().await;
    story.write("total.rs", HALF);
    story.write("docs.md", HALF);
    let marked = has_marks(story.finish(&ours, &main).await, &["docs.md", "total.rs"]);
    assert_eq!(marked[1].as_examples(), None);
    let mut agreed = examples(&marked[..1]);

    // Not even if someone makes one up.
    let made_up = ExampleMarks::saved("total.rs".into(), marked[1].id.clone());
    agreed.examples.push(made_up);
    let finished = story.finish_with(&ours, &main, &agreed).await;

    has_marks(finished, &["total.rs"]);
    story.write("total.rs", "ours\ntheirs\n");
    let finished = story.finish_with(&ours, &main, &agreed).await;
    finished.expect("finish");
}

/// Nothing knows of the merge any more, but its marks name the commits.
#[tokio::test]
async fn marks_of_a_forgotten_merge_are_no_examples() {
    let (story, _, _) = in_conflict().await;
    let open = story.still_open().await;
    story.forget(Some(&open)).await.expect("forget");

    let marked = has_marks(story.try_commit(&story.head()).await, &["total.rs"]);

    assert_eq!(marked[0].as_examples(), None);
}

/// Git writes them so if `.gitattributes` says so.
#[tokio::test]
async fn marks_of_another_size_are_found() {
    let rules = "* conflict-marker-size=32\n";
    let files = [(".gitattributes", rules), ("a.rs", "one\n")];
    let story = Story::with_files(&files).await;
    story.write("a.rs", "ours\n");
    story.commit(&story.start).await;
    let main = story.main_moves(&[("a.rs", "main\n")], &[]).await;
    let words = ["merge", "--quiet", main.as_str()];
    let merged = story.world.try_git(story.folder.path(), &words);
    assert!(!merged.status.success(), "it is in conflict");
    let text = story.read("a.rs").expect("text");
    assert!(text.contains(&"<".repeat(32)), "{text}");
    story.git(&["add", "--all"]);
    story.git(&["commit", "--quiet", "-m", "marks"]);

    has_marks(story.world.push(&story.folder).await, &["a.rs"]);
}

/// Main has moved on since, and then the examples in it are not ours either.
#[tokio::test]
async fn an_older_main_merged_by_hand_is_no_alarm() {
    let story = Story::new().await;
    story.write("mine.rs", "mine\n");
    let ours = story.commit(&story.start).await;
    let older = story.main_moves(&[("docs.md", HALF)], &[]).await;
    story.main_moves(&[("docs.md", "short\n")], &[]).await;
    story.git(&["merge", "--quiet", "-m", "by hand", older.as_str()]);
    story.write("mine.rs", "more\n");

    let committed = story.try_commit(&ours).await;

    assert!(committed.is_ok(), "{committed:?}");
    story.write("new.md", HALF);
    has_marks(story.try_commit(&story.head()).await, &["new.md"]);
}

/// A conflict of ours stays one in a file that got another name.
#[tokio::test]
async fn marks_in_a_file_with_a_new_name_are_a_conflict() {
    let story = Story::new().await;
    story.write("total.rs", "ours\n");
    let ours = story.commit(&story.start).await;
    let main = story.main_moves(&[("total.rs", "main\n")], &[]).await;
    conflict(story.merge(&ours, &main).await);
    std::fs::rename(story.path("total.rs"), story.path("sum.rs")).expect("rename");

    let marked = has_marks(story.finish(&ours, &main).await, &["sum.rs"]);

    assert!(marked[0].is_conflict);
}
