//! An import that is stopped or disturbed at any moment.

use std::fs;
use std::time::Duration;

use super::world::{BRANCH, World};
use crate::git::deadline::Deadline;
use crate::git::stand_in::StandIn;
use crate::git::switch::{JOURNAL, Switch, switch};
use crate::git::{Busy, Commit, GitError, WorkFolder};

/// A work folder with the files of a new commit, but the branch and the index
/// of the old one, as after an agent.
struct Ready {
    world: World,
    folder: WorkFolder,
    old: Commit,
    new: Commit,
}

impl Ready {
    async fn new() -> Self {
        let world = World::new().await;
        let folder = world.create().await;
        let old = world.commit_of(folder.path(), "HEAD");
        let new = world.work(&folder, "round.rs");
        world.git_in(folder.path(), &["reset", "--quiet", "HEAD~1"]);
        Self {
            world,
            folder,
            old,
            new,
        }
    }

    async fn own(&self) -> StandIn<'_> {
        let own = StandIn::of_folder(self.world.folders.store(), self.folder.path()).await;
        own.expect("stand-in")
    }

    async fn switch(&self, own: &StandIn<'_>) -> Result<(), GitError> {
        let deadline = Deadline::new(&self.folder, Duration::from_secs(60));
        switch(own, &self.folder, &self.old, &self.new, &deadline).await
    }

    fn git(&self, words: &[&str]) -> String {
        self.world.git_in(self.folder.path(), words)
    }

    /// The branch and the index are both old or both new, and nothing is left.
    fn assert_whole(&self, new: bool, name: &str) {
        let (commit, status) = if new {
            (&self.new, "")
        } else {
            (&self.old, "?? round.rs")
        };
        assert_eq!(
            &self.world.commit_of(self.folder.path(), BRANCH),
            commit,
            "{name}"
        );
        assert_eq!(self.git(&["status", "--porcelain"]), status, "{name}");
        for left in [JOURNAL, "index.lock"] {
            assert!(!self.folder.data().join(left).exists(), "{name}: {left}");
        }
    }
}

/// Runs only the first steps, as if the program had been stopped then.
async fn stop_after(ready: &Ready, steps: usize) {
    let own = ready.own().await;
    let begun = Switch::prepare(&own, &ready.folder, &ready.old, &ready.new).await;
    let begun = begun.expect("prepare");
    begun.begin().await.expect("begin");
    if steps > 0 {
        begun.lock().await.expect("lock");
    }
    if steps > 1 {
        begun.move_branch().await.expect("move");
    }
    if steps > 2 {
        begun.place_index().await.expect("place");
    }
}

#[tokio::test]
async fn whatever_comes_next_ends_an_import_that_was_cut_off() {
    for steps in 0..=3 {
        for next in ["state", "list", "enter", "import"] {
            let ready = Ready::new().await;
            stop_after(&ready, steps).await;
            let (folders, folder) = (&ready.world.folders, &ready.folder);

            match next {
                "state" => {
                    let state = folders.state(folder, None).await.expect("state");
                    let is_new = state.commit.as_ref() == Some(&ready.new);
                    assert_eq!(is_new, steps > 0);
                }
                "list" => assert_eq!(folders.list().await.expect("list").len(), 1),
                "enter" => drop(folders.enter(folder).await.expect("enter")),
                _ => drop(folders.import(folder).await.expect("import")),
            }

            ready.assert_whole(steps > 0, &format!("{next} after step {steps}"));
        }
    }
}

/// The user believes what the message of Git says, and deletes the lock.
#[tokio::test]
async fn an_import_ends_well_without_its_lock() {
    for (steps, uses_git) in [(1, false), (2, false), (2, true)] {
        let ready = Ready::new().await;
        stop_after(&ready, steps).await;
        fs::remove_file(ready.folder.data().join("index.lock")).expect("delete");
        if uses_git {
            fs::write(ready.folder.path().join("total.rs"), "staged").expect("write");
            ready.git(&["add", "total.rs"]);
        }

        ready.world.folders.list().await.expect("list");

        if uses_git {
            assert_eq!(ready.git(&["show", ":total.rs"]), "staged");
        } else {
            ready.assert_whole(steps > 1, &format!("after step {steps}"));
        }
    }
}

#[tokio::test]
async fn a_lock_of_git_is_left_alone() {
    let ready = Ready::new().await;
    let lock = ready.folder.data().join("index.lock");
    stop_after(&ready, 2).await;
    fs::remove_file(&lock).expect("delete");
    fs::write(&lock, "").expect("write");

    let entered = ready.world.folders.enter(&ready.folder).await;

    assert_eq!(entered.map(drop), Err(GitError::Busy(Busy::GitRunning)));
    assert!(lock.exists());
    fs::remove_file(&lock).expect("delete");
    ready.world.folders.list().await.expect("list");
    ready.assert_whole(true, "later");
}

/// The user commits or stages something while the import runs.
#[tokio::test]
async fn what_the_user_does_meanwhile_is_not_replaced() {
    let ready = Ready::new().await;
    let own = ready.own().await;
    let mine = ready.world.work(&ready.folder, "mine.rs");

    let switched = ready.switch(&own).await;

    assert!(switched.is_err());
    assert_eq!(ready.world.commit_of(ready.folder.path(), BRANCH), mine);
    assert!(!ready.folder.data().join("index.lock").exists());
    assert!(!ready.folder.data().join(JOURNAL).exists());
}

#[tokio::test]
async fn marks_of_the_user_stay() {
    let ready = Ready::new().await;
    ready.git(&["update-index", "--assume-unchanged", "total.rs"]);
    ready.git(&["update-index", "--skip-worktree", "src/tax.rs"]);
    let own = ready.own().await;

    let switched = ready.switch(&own).await;

    assert_eq!(switched, Ok(()));
    let marks = ready.git(&["ls-files", "-v", "total.rs", "src/tax.rs", "round.rs"]);
    assert_eq!(marks, "H round.rs\nS src/tax.rs\nh total.rs");
}

#[tokio::test]
async fn what_was_staged_a_moment_ago_stops_it() {
    let ready = Ready::new().await;
    fs::write(ready.folder.path().join("total.rs"), "staged").expect("write");
    ready.git(&["add", "total.rs"]);
    let own = ready.own().await;

    let switched = ready.switch(&own).await;

    assert_eq!(switched, Err(GitError::Staged(vec!["total.rs".into()])));
    assert_eq!(ready.git(&["show", ":total.rs"]), "staged");
}

/// The index of both commits is the same then.
#[tokio::test]
async fn a_commit_without_changes_leaves_no_lock_behind() {
    for steps in 0..=3 {
        let mut ready = Ready::new().await;
        ready.git(&["stash", "--quiet", "--include-untracked"]);
        ready.git(&["commit", "--quiet", "--allow-empty", "-m", "empty"]);
        ready.new = ready.world.commit_of(ready.folder.path(), "HEAD");
        ready.git(&["reset", "--quiet", "HEAD~1"]);
        stop_after(&ready, steps).await;

        ready.world.folders.list().await.expect("list");

        let new = if steps > 0 { &ready.new } else { &ready.old };
        assert_eq!(&ready.world.commit_of(ready.folder.path(), BRANCH), new);
        let state = ready.world.folders.state(&ready.folder, None).await;
        assert_eq!(state.expect("state").doing, None);
        assert!(!ready.folder.data().join("index.lock").exists(), "{steps}");
    }
}

/// The user stages something while the lock isn't there yet.
#[tokio::test]
async fn an_index_that_changed_meanwhile_is_not_replaced() {
    let ready = Ready::new().await;
    let own = ready.own().await;
    let begun = Switch::prepare(&own, &ready.folder, &ready.old, &ready.new).await;
    let begun = begun.expect("prepare");
    begun.begin().await.expect("begin");
    fs::write(ready.folder.path().join("total.rs"), "staged").expect("write");
    ready.git(&["add", "total.rs"]);
    begun.lock().await.expect("lock");

    ready.world.folders.list().await.expect("list");

    assert_eq!(ready.git(&["show", ":total.rs"]), "staged");
    let branch = ready.world.commit_of(ready.folder.path(), BRANCH);
    assert_eq!(branch, ready.old);
}

/// Git makes a new branch in spite of the lock.
#[tokio::test]
async fn an_import_that_was_cut_off_leaves_other_branches_alone() {
    for steps in 1..=2 {
        let ready = Ready::new().await;
        stop_after(&ready, steps).await;
        ready.git(&["checkout", "-b", "side"]);

        ready.world.folders.list().await.expect("list");

        let staged = ready.git(&["diff", "--cached", "--name-only"]);
        assert_eq!(staged, "", "after step {steps}");
        let branch = ready.world.commit_of(ready.folder.path(), BRANCH);
        let expected = if steps > 1 { &ready.new } else { &ready.old };
        assert_eq!(&branch, expected, "after step {steps}");
        assert!(!ready.folder.data().join("index.lock").exists());
    }
}

/// The user goes to a branch at the old commit after ours has moved.
#[tokio::test]
async fn the_new_index_is_only_for_the_new_commit() {
    let ready = Ready::new().await;
    ready.git(&["branch", "side"]);
    stop_after(&ready, 2).await;
    ready.git(&["symbolic-ref", "HEAD", "refs/heads/side"]);

    ready.world.folders.list().await.expect("list");

    assert_eq!(ready.git(&["diff", "--cached", "--name-only"]), "");
    let branch = ready.world.commit_of(ready.folder.path(), BRANCH);
    assert_eq!(branch, ready.new);
}
