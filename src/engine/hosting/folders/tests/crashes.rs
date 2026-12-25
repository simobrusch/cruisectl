//! The engine dies in the middle of a step, and the next one goes on.

use std::cell::Cell;
use std::rc::Rc;

use super::*;
use crate::git::stops::{run_until, watch};

/// Both have changed the same line, and the agent has solved it. Returns the commit
/// before, and the files.
async fn solved(site: &Site) -> (Sha, Tree) {
    let base = site.make().await;
    site.write("total.rs", "ours\n").await;
    let head = site.commit(&base).await;
    site.main_moves("total.rs", "theirs\n");
    let merged = site.folders.merge_main(&place(), &head).await;
    assert!(matches!(merged, Ok(Merged::Conflict { .. })), "{merged:?}");
    site.write("total.rs", "ours\ntheirs\n").await;
    let tree = site.folders.tree(&place()).await.expect("tree");
    (head, tree)
}

/// The branch has the commit some steps before the merge counts as done.
#[tokio::test]
async fn a_merge_whose_commit_was_cut_short_still_waits_until_it_is_done_again() {
    let steps = Rc::new(Cell::new(0));
    let site = Site::new().await;
    let (head, tree) = solved(&site).await;
    let place = place();
    let count = steps.clone();
    let work = site.folders.commit(&place, &head, &tree, "Round");
    let done = watch(move || count.set(count.get() + 1), Box::pin(work)).await;
    assert!(done.is_ok(), "{done:?}");

    let mut had_commit = 0;
    for from_end in [5, 12] {
        let site = Site::new().await;
        let (head, tree) = solved(&site).await;
        let work = site.folders.commit(&place, &head, &tree, "Round");
        let done = run_until(steps.get() - from_end, Box::pin(work)).await;
        assert_eq!(done, None);
        let next = folders(&site.world, &site.settings);
        let before = next.newest(&place).await.expect("a look");
        if !before.has_open_merge {
            assert_ne!(before.commit, head, "{from_end}");
            let pushed = next.push(&place, &before.commit).await;
            assert_eq!(pushed, Ok(()), "{from_end}");
            continue;
        }
        had_commit += usize::from(before.commit != head);

        let commit = next.commit(&place, &head, &tree, "Round").await;

        let commit = commit.expect("commit").expect("a commit");
        if before.commit != head {
            assert_eq!(
                commit, before.commit,
                "a second one, {from_end} from the end"
            );
        }
        let after = next.newest(&place).await.expect("a look");
        assert!(!after.has_open_merge, "{from_end}");
        assert_eq!(next.push(&place, &commit).await, Ok(()), "{from_end}");
    }
    assert!(
        had_commit > 0,
        "no crash came between the commit and its end"
    );
}

/// By then, nothing may have changed.
#[tokio::test]
async fn a_merge_into_another_commit_is_a_question_and_stays() {
    let site = Site::new().await;
    let (_, tree) = solved(&site).await;
    let other = Sha("a".repeat(40));

    let left = site.folders.leave_merge(&place(), Some(&other)).await;

    let failure = left.expect_err("a question");
    assert!(!failure.again, "{failure:?}");
    assert_eq!(site.folders.tree(&place()).await, Ok(tree));
    let newest = site.folders.newest(&place()).await.expect("a look");
    assert!(newest.has_open_merge);
}
