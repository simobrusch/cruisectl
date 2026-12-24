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
