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
        if before.open_merge.is_none() {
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
        assert!(after.open_merge.is_none(), "{from_end}");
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
    assert!(newest.open_merge.is_some());
}

/// The branch and main have both changed the same line, or not. Returns the commits of both.
async fn before_merge(file: &str) -> (Site, Sha, Sha) {
    let site = Site::new().await;
    let base = site.make().await;
    site.write(file, "ours\n").await;
    let head = site.commit(&base).await;
    let main = site.main_moves("total.rs", "theirs\n");
    (site, head, main)
}

async fn steps_of_a_merge(file: &str) -> usize {
    let steps = Rc::new(Cell::new(0));
    let (site, head, _) = before_merge(file).await;
    let (place, count) = (place(), steps.clone());
    let work = site.folders.merge_main(&place, &head);
    let done = watch(move || count.set(count.get() + 1), Box::pin(work)).await;
    assert!(done.is_ok(), "{done:?}");
    steps.get()
}

/// There is nothing in it that anybody could be asked about.
#[tokio::test]
async fn a_merge_without_a_conflict_whose_commit_is_there_goes_on_by_itself() {
    let place = place();
    let steps = steps_of_a_merge("new.rs").await;
    let mut had_commit = 0;
    for from_end in [1, 6, 11, 14] {
        let (site, head, main) = before_merge("new.rs").await;
        let work = site.folders.merge_main(&place, &head);
        let done = run_until(steps - from_end, Box::pin(work)).await;
        assert_eq!(done, None);

        let next = folders(&site.world, &site.settings);
        let newest = next.newest(&place).await.expect("a look");

        if newest.commit != head {
            had_commit += 1;
            assert_eq!(newest.parents, [head, main], "{from_end}");
            let is_ours = |merged| merged == newest.tree;
            assert!(newest.open_merge.is_none_or(is_ours), "{from_end}");
        }
    }
    assert!(had_commit > 0, "no crash came after the commit");
}

/// The next look has to tell it from a merge of ours, which can be done again.
#[tokio::test]
async fn a_merge_that_the_user_has_solved_after_a_crash_is_not_taken_for_ours() {
    let place = place();
    let steps = steps_of_a_merge("total.rs").await;
    let mut was_open = 0;
    for from_end in [1, 8] {
        let (site, head, main) = before_merge("total.rs").await;
        let work = site.folders.merge_main(&place, &head);
        let done = run_until(steps - from_end, Box::pin(work)).await;
        assert_eq!(done, None);
        let next = folders(&site.world, &site.settings);
        let before = next.newest(&place).await.expect("a look");
        was_open += usize::from(before.open_merge.is_some());

        let folder = site.folder().await;
        let git = |words: &[&str]| site.world.git_in(&folder, words);
        git(&["reset", "--quiet", "--hard"]);
        git(&[
            "merge",
            "--quiet",
            "--no-commit",
            "--strategy=ours",
            &main.0,
        ]);
        site.write("total.rs", "solved by the user\n").await;
        git(&["commit", "--quiet", "--all", "--message=mine"]);

        let newest = next.newest(&place).await.expect("a look");
        assert_eq!(newest.parents, [head, main], "{from_end}");
        assert_eq!(newest.open_merge.is_some(), before.open_merge.is_some());
        assert_ne!(newest.open_merge, Some(newest.tree), "{from_end}");
    }
    assert!(was_open > 0, "no crash came while the merge was open");
}
