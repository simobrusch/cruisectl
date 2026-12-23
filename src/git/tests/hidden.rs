//! Commits that are not on the branch of the story, wherever they can hide.

use std::fs;

use super::remove::{commit, kept};
use super::world::{BRANCH, World};
use crate::git::{Kept, WorkFolder};

/// Steps that leave work where no branch leads to it. The first word `write`
/// is for a file.
type Hidden = (&'static str, &'static [&'static [&'static str]], Why);

/// Why the work folder has to stay.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    Unpushed,
    Forgotten,
}

impl Why {
    pub fn is(self, kept: &Kept) -> bool {
        match kept {
            Kept::Unpushed => self == Self::Unpushed,
            Kept::Forgotten(commits) => self == Self::Forgotten && commits.count() > 0,
            _ => false,
        }
    }
}

const DETACH: &[&str] = &["checkout", "--quiet", "--detach"];
const COMMIT: &[&str] = &["commit", "--quiet", "--allow-empty", "-m", "mine"];
const BACK: &[&str] = &["checkout", "--quiet", "-"];

pub const HIDDEN: [Hidden; 6] = [
    ("detached", &[DETACH, COMMIT], Why::Unpushed),
    (
        "back on the branch",
        &[DETACH, COMMIT, BACK],
        Why::Forgotten,
    ),
    (
        "a private ref",
        &[
            DETACH,
            COMMIT,
            &["update-ref", "refs/worktree/keep", "HEAD"],
            BACK,
        ],
        Why::Unpushed,
    ),
    (
        "a stash",
        &[&["write", "total.rs", "changed"], &["stash"]],
        Why::Unpushed,
    ),
    ("a tag", &[&["tag", "-a", "v1", "-m", "x"]], Why::Unpushed),
    ("a commit that was not imported", &[COMMIT], Why::Unpushed),
];

#[tokio::test]
async fn commits_outside_of_the_branch_keep_it() {
    type Hide = fn(&World, &WorkFolder);
    let detached: Hide = |world, folder| {
        world.git_in(folder.path(), &["checkout", "--quiet", "--detach"]);
        commit(world, folder.path());
    };
    let back: Hide = |world, folder| {
        world.git_in(folder.path(), &["checkout", "--quiet", "--detach"]);
        commit(world, folder.path());
        world.git_in(folder.path(), &["checkout", "--quiet", BRANCH]);
    };
    let private: Hide = |world, folder| {
        world.git_in(folder.path(), &["checkout", "--quiet", "--detach"]);
        commit(world, folder.path());
        world.git_in(folder.path(), &["update-ref", "refs/worktree/keep", "HEAD"]);
        world.git_in(folder.path(), &["checkout", "--quiet", BRANCH]);
        fs::remove_dir_all(folder.path().join(".git/logs")).expect("delete");
    };
    let stash: Hide = |world, folder| {
        fs::write(folder.path().join("total.rs"), "changed").expect("write");
        world.git_in(folder.path(), &["stash"]);
    };
    let old_stash: Hide = |world, folder| {
        for text in ["one more", "two more"] {
            fs::write(folder.path().join("total.rs"), text).expect("write");
            world.git_in(folder.path(), &["stash"]);
        }
        world.git_in(folder.path(), &["stash", "drop"]);
    };
    let tag: Hide = |world, folder| {
        world.git_in(folder.path(), &["tag", "-a", "v1", "-m", "notes"]);
    };
    let file: Hide = |world, folder| {
        fs::write(folder.path().join("build.log"), "x").expect("write");
        let id = world.git_in(folder.path(), &["hash-object", "-w", "build.log"]);
        world.git_in(folder.path(), &["update-ref", "refs/notes/x", &id]);
        fs::remove_file(folder.path().join("build.log")).expect("delete");
    };
    let amended: Hide = |world, folder| {
        commit(world, folder.path());
        world.git_in(folder.path(), &["reset", "--quiet", "--hard", "HEAD~1"]);
    };
    let cases = [
        ("detached", detached, Why::Unpushed),
        ("back on the branch", back, Why::Forgotten),
        ("a private ref", private, Why::Unpushed),
        ("a stash", stash, Why::Unpushed),
        ("one of two stashes", old_stash, Why::Unpushed),
        ("a tag", tag, Why::Unpushed),
        ("a file in a ref", file, Why::Unpushed),
        ("dropped", amended, Why::Forgotten),
    ];
    for (name, hide, expected) in cases {
        let world = World::new().await;
        let folder = world.pushed().await;
        hide(&world, &folder);
        assert!(expected.is(&kept(&world, &folder).await), "{name}");
    }
}

#[tokio::test]
async fn false_replacements_and_grafts_do_not_count() {
    let world = World::new().await;
    let folder = world.pushed().await;
    let pushed = world.commit_of(folder.path(), "HEAD");
    let more = world.work(&folder, "more.rs");
    // Both claim that the pushed commit comes after the new one.
    let grafts = folder.path().join(".git/info/grafts");
    fs::write(grafts, format!("{pushed} {more}\n")).expect("write");
    let words = ["replace", "--graft", pushed.as_str(), more.as_str()];
    world.git_in(folder.path(), &words);

    assert_eq!(kept(&world, &folder).await, Kept::Unpushed);
}

/// Others delete their branches and tags all the time. The clone still has
/// their names from the day it was made.
#[tokio::test]
async fn what_others_deleted_at_the_remote_does_not_keep_it() {
    let world = World::new().await;
    world.git_in("remote", &["branch", "theirs", "main"]);
    world.colleague_pushes("theirs");
    world.git_in("colleague", &["tag", "-a", "v1", "-m", "v1"]);
    world.git_in("colleague", &["push", "--quiet", "origin", "v1"]);
    world.folders.store().fetch().await.expect("fetch");
    let folder = world.pushed().await;
    world.git_in(folder.path(), &["checkout", "--quiet", "origin/theirs"]);
    world.git_in(folder.path(), &["checkout", "--quiet", BRANCH]);
    world.git_in("remote", &["branch", "-D", "theirs"]);
    world.git_in("remote", &["tag", "-d", "v1"]);

    let removed = world.remove(&folder).await;

    assert!(removed.is_ok(), "{removed:?}");
}

#[tokio::test]
async fn a_new_commit_is_not_from_the_remote_under_any_name() {
    let world = World::new().await;
    for name in ["refs/remotes/origin/theirs", "refs/tags/v1"] {
        let folder = world.pushed().await;
        world.git_in(folder.path(), &["checkout", "--quiet", "--detach"]);
        commit(&world, folder.path());
        world.git_in(folder.path(), &["update-ref", name, "HEAD"]);
        world.git_in(folder.path(), &["checkout", "--quiet", BRANCH]);

        assert_eq!(kept(&world, &folder).await, Kept::Unpushed, "{name}");

        fs::remove_dir_all(folder.path()).expect("delete");
        world.git_in("remote", &["branch", "-D", BRANCH]);
        world.folders.store().fetch().await.expect("fetch");
    }
}
