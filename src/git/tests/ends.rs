//! Main can also change only the ends of lines, in a file that is in conflict.

use super::exact::{Case, NOBODY, PAY, silent};
use crate::git::Missing;

fn returns(text: &str) -> String {
    text.replace('\n', "\r\n")
}

#[tokio::test]
async fn ends_of_lines_that_main_has_changed_are_not_lost_in_a_conflict() {
    let ours = PAY.replace("a = 1", "a = 9");
    let main = returns(PAY);
    let solutions = [("as ours", ours.clone())];
    assert_eq!(silent([PAY, &ours, &main], &solutions).await, NOBODY);
    let good = [("with main's", returns(&ours))];
    assert_eq!(silent([PAY, &ours, &main], &good).await, ["with main's"]);

    let solutions = [("as ours", returns(&ours))];
    let base = returns(PAY);
    assert_eq!(
        silent([&base, &returns(&ours), PAY], &solutions).await,
        NOBODY
    );
    let good = [("with main's", ours.clone())];
    assert_eq!(
        silent([&base, &returns(&ours), PAY], &good).await,
        ["with main's"]
    );
}

/// Two spaces at the end begin a new line in Markdown.
#[tokio::test]
async fn space_at_the_end_that_main_has_added_is_not_lost_in_a_conflict() {
    let base = "one\ntwo\nthree\nfour\n";
    let ours = "one\ntwo\nours\nthree\nfour\n";
    let main = "one\ntwo  \nnew\nthree\nfour\n";
    let solutions = [("none", "one\ntwo\nours\nnew\nthree\nfour\n".to_string())];
    assert_eq!(silent([base, ours, main], &solutions).await, NOBODY);
    let good = [("all", "one\ntwo  \nours\nnew\nthree\nfour\n".to_string())];
    assert_eq!(silent([base, ours, main], &good).await, ["all"]);

    // We have changed the same line.
    let ours = "one\nzwei\nthree\nfour\n";
    let solutions = [("none", "one\nzwei\nnew\nthree\nfour\n".to_string())];
    assert_eq!(silent([base, ours, main], &solutions).await, NOBODY);
    let good = [("all", "one\nzwei  \nnew\nthree\nfour\n".to_string())];
    assert_eq!(silent([base, ours, main], &good).await, ["all"]);
}

/// A loss of lines doesn't hide that of the ends.
#[tokio::test]
async fn ends_of_lines_are_a_question_of_their_own() {
    let main = returns(&PAY.replace("c = 3", "c = 30"));
    // With a conflict, and without one.
    for ours in [PAY.replace("a = 1", "a = 9"), PAY.to_string()] {
        let case = Case::texts([PAY, &ours, &main]).await;
        case.story.write("f", &ours);
        let missing = case.missing().await;
        let has = |is: fn(&Missing) -> bool| missing.iter().any(|change| is(&change.what));
        assert!(has(|what| *what == Missing::LineEnds), "{missing:?}");
        assert!(
            has(|what| matches!(what, Missing::Lines { .. })),
            "{missing:?}"
        );
    }
}

/// Main doesn't have to change an end for it to be main's.
#[tokio::test]
async fn ends_of_lines_that_main_has_are_not_lost_in_a_conflict() {
    let [base, ours, main] = ["1\n2\n3\n", "1\n2 o\n3\n", "1\n2 m\nnew\n3\n"].map(returns);
    let good = "1\n2 o\n2 m\nnew\n3\n";
    let solutions = [
        ("all", good.to_string()),
        ("main's new line", returns(good).replace("new\r", "new")),
        ("an old line", returns(good).replace("3\r", "3")),
    ];
    let texts = [&*base, &*ours, &*main];
    assert_eq!(silent(texts, &solutions).await, NOBODY);
    assert_eq!(silent(texts, &[("good", returns(good))]).await, ["good"]);

    let texts = [
        "one\ntwo\nthree\n",
        "one\nzwei\nthree\n",
        "one\nnew  \nmore\nthree\n",
    ];
    let good = "one\nzwei\nnew  \nmore\nthree\n";
    let solutions = [
        ("space", good.replace("new  ", "new")),
        (
            "space of a moved line",
            "one\nmore\nzwei\nnew\nthree\n".into(),
        ),
    ];
    assert_eq!(silent(texts, &solutions).await, NOBODY);
    assert_eq!(silent(texts, &[("good", good.into())]).await, ["good"]);
}

/// A line with both changes needs main's end too.
#[tokio::test]
async fn the_end_of_a_line_with_both_changes_is_as_main_has_it() {
    let texts = ["s\nf(a)\nz\n", "s\nf(a, o)\nz\n", "s\nf(a, m)  \nz\n"];
    let solutions = [("none", "s\nf(a, o, m)\nz\n".to_string())];
    assert_eq!(silent(texts, &solutions).await, NOBODY);
    let good = [("main's", "s\nf(a, o, m)  \nz\n".to_string())];
    assert_eq!(silent(texts, &good).await, ["main's"]);
}

#[tokio::test]
async fn the_end_of_the_last_line_that_main_has_is_not_lost_in_a_conflict() {
    let texts = ["1\n2", "1 o\n2", "1 m\n2\n"];
    let solutions = [("none", "1 o\n1 m\n2".to_string())];
    assert_eq!(silent(texts, &solutions).await, NOBODY);
    let good = [("main's", "1 o\n1 m\n2\n".to_string())];
    assert_eq!(silent(texts, &good).await, ["main's"]);

    // Main has taken it away.
    let texts = ["1\n2\n", "1 o\n2\n", "1 m\n2"];
    assert_eq!(silent(texts, &good).await, NOBODY);
    let good = [("main's", "1 o\n1 m\n2".to_string())];
    assert_eq!(silent(texts, &good).await, ["main's"]);
}

#[tokio::test]
async fn ends_of_lines_that_only_we_have_changed_do_not_ask() {
    let base = "one\ntwo\nthree\nfour";
    let ours = "one  \nzwei\nthree\nfour\n";
    let main = "one\nnew\nthree\nfour";
    let good = [("ours", "one  \nzwei\nnew\nthree\nfour\n".to_string())];
    assert_eq!(silent([base, ours, main], &good).await, ["ours"]);

    // The other way round.
    let base = "one  \ntwo\nthree\nfour\n";
    let ours = "one\nzwei\nthree\nfour";
    let main = "one  \nnew\nthree\nfour\n";
    let good = [("ours", "one\nzwei\nnew\nthree\nfour".to_string())];
    assert_eq!(silent([base, ours, main], &good).await, ["ours"]);
}
