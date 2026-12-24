//! A merge that nobody has looked at yet stays here.

use super::finish::{agent_merges, in_conflict};
use super::story::Story;
use super::world::{BRANCH, has_sandbox};
use crate::git::stops::run_until;
use crate::git::{Commit, GitError, MainMerged, Refused};

/// The agent merges with this in `src/tax.rs`, which only main has changed, and
/// in `total.rs`. Its commit is on the branch then.
async fn merged_by_the_agent(tax: &str, total: Option<&str>) -> Option<(Story, Commit, Commit)> {
    let (story, ours, main) = in_conflict().await;
    if !has_sandbox(&story.world.git) {
        return None;
    }
    let agent = story.world.prepare(&story.folder).await;
    story.write("src/tax.rs", tax);
    if let Some(total) = total {
        story.write("total.rs", total);
    }
    let theirs = agent_merges(&story, &agent, &main);
    story.tree().await;
    assert_eq!(story.head(), theirs);
    Some((story, ours, main))
}

async fn is_not_pushed(story: &Story) {
    let waits = GitError::Refused(Refused::MergeWaits);
    assert!(
        waits
            .to_string()
            .ends_with("forget it if you have sorted it out by hand.")
    );
    assert_eq!(story.world.push(&story.folder).await, Err(waits));
    let branches = story.world.git_in("remote", &["branch", "--list", BRANCH]);
    assert_eq!(branches, "");
}

#[tokio::test]
async fn a_merge_with_marks_is_not_pushed() {
    let Some((story, ours, main)) = merged_by_the_agent("taxes\n", None).await else {
        return;
    };

    is_not_pushed(&story).await;

    let marks = Refused::Markers(vec!["total.rs".into()]);
    let finished = story.finish(&ours, &main).await;
    assert_eq!(finished, Err(GitError::Refused(marks)));
    story.write("total.rs", "both\n");
    story.finish(&ours, &main).await.expect("finish");
    story.world.push(&story.folder).await.expect("push");
}

#[tokio::test]
async fn a_merge_that_drops_what_main_changed_is_not_pushed() {
    let (start, _, _) = in_conflict().await;
    let old = start.git(&["show", &format!("{}:src/tax.rs", start.start)]) + "\n";
    let Some((story, ours, main)) = merged_by_the_agent(&old, Some("both\n")).await else {
        return;
    };

    is_not_pushed(&story).await;

    let dropped = Refused::Dropped(vec!["src/tax.rs".into()]);
    let finished = story.finish(&ours, &main).await;
    assert_eq!(finished, Err(GitError::Refused(dropped)));
}

#[tokio::test]
async fn nothing_is_pushed_while_a_conflict_waits() {
    let (story, _, _) = in_conflict().await;

    is_not_pushed(&story).await;

    story.undo().await.expect("undone");
    story.world.push(&story.folder).await.expect("push");
}

/// The user has gone on without the merge, and nothing has to be deleted by hand.
pub async fn works_again(story: &Story, main: &Commit) {
    let head = story.head();
    let half = story.world.folders.half_merge(&story.folder).await;
    assert_eq!(half, Ok(None));
    assert_eq!(story.world.push(&story.folder).await, Ok(head.clone()));
    let nothing = story.try_commit(&head).await.expect("commit");
    assert_eq!(nothing.commit, None);
    let merged = story.merge(&head, main).await;
    let is_conflict = matches!(merged, Ok(MainMerged::Conflict { .. }));
    assert!(is_conflict, "{merged:?}");
}

/// Also what Git ignores: main has such a file, and it would be in the way.
pub fn throw_away(story: &Story) {
    story.git(&["reset", "--quiet", "--hard"]);
    story.git(&["clean", "--quiet", "--force", "-d", "-x"]);
}

/// The files still have the merge, but the commit below is another one.
#[tokio::test]
async fn an_undo_goes_back_to_a_commit_that_was_changed() {
    let (story, _, main) = in_conflict().await;
    story.git(&["commit", "--quiet", "--amend", "-m", "other words"]);
    story.push_by_hand().await;
    let head = story.head();
    let waits = Err(GitError::Refused(Refused::MergeWaits));
    assert_eq!(story.world.push(&story.folder).await, waits);

    let undone = story.undo().await.expect("undone");

    assert_eq!((undone.to, story.head()), (head.clone(), head));
    assert_eq!(story.read("total.rs").as_deref(), Some("ours\n"));
    assert_eq!(story.status(), "");
    works_again(&story, &main).await;
}

/// It has main's other changes, so the merge can still be finished.
#[tokio::test]
async fn a_solution_that_was_committed_without_a_merge_still_waits() {
    let (story, ours, main) = in_conflict().await;
    story.write("total.rs", "both\n");
    story.git(&["add", "--all"]);
    story.git(&["commit", "--quiet", "-m", "solved"]);
    assert_eq!(story.status(), "");

    let finished = story.finish(&ours, &main).await.expect("finish");

    let parents = story.parents(&finished.commit.expect("a commit"));
    assert_eq!(parents[1], main);
}

/// Nobody can tell this from a merge that was thrown away, so it asks.
#[tokio::test]
async fn a_conflict_can_be_solved_as_it_was_before() {
    let story = Story::new().await;
    story.write("total.rs", "ours\n");
    let ours = story.commit(&story.start).await;
    let main = story.main_moves(&[("total.rs", "main\n")], &[]).await;
    let merged = story.merge(&ours, &main).await;
    assert!(matches!(merged, Ok(MainMerged::Conflict { .. })));
    story.write("total.rs", "ours\n");

    let asks = story.finish(&ours, &main).await;

    let files = vec!["total.rs".into()];
    let why = Refused::Dropped(files.clone());
    assert_eq!(asks, Err(GitError::Refused(why)));
    let folders = &story.world.folders;
    let agreed = folders.finish_merge(&story.folder, &ours, &main, &files);
    let commit = agreed.await.expect("finish").commit.expect("a commit");
    assert_eq!(story.parents(&commit), [ours, main]);
}

/// All files are back before the branch is.
#[tokio::test]
async fn an_undo_that_was_cut_off_goes_on() {
    for after in (0..600).step_by(7) {
        let (mut story, ours, _) = in_conflict().await;
        let words = ["commit", "--quiet", "--allow-empty", "-m", "nothing"];
        story.git(&words);

        let done = run_until(after, Box::pin(story.undo())).await;
        story.world.start_again().await;
        story.undo().await;

        assert_eq!(story.head(), ours, "{after}");
        assert_eq!(story.status(), "", "{after}");
        if done.is_some() {
            return;
        }
    }
    panic!("it never comes to its end");
}
