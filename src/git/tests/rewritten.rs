//! The remote has rewritten its history.

use std::ffi::OsStr;
use std::fs;
use std::os::unix::ffi::OsStrExt;

use super::remove::kept;
use super::world::{BRANCH, World};
use crate::git::memory::with_end;
use crate::git::{Commit, GitError, Kept, WorkFolder};

/// The newest commit of `main` is replaced by another one.
fn rewrite(world: &World) {
    world.git_in("repo", &["commit", "--quiet", "--amend", "-m", "other"]);
    world.git_in("repo", &["push", "--quiet", "--force", "origin", "main"]);
}

/// With a file that belongs to a filter, from the time before the rewrite.
async fn with_two_commits() -> World {
    let world = World::new().await;
    world.write("repo/.gitattributes", "*.bin filter=lfs\n");
    world.write("repo/a.bin", "x");
    world.git_in("repo", &["add", "."]);
    world.git_in("repo", &["commit", "--quiet", "-m", "more"]);
    world.git_in("repo", &["push", "--quiet", "origin", "main"]);
    world.folders.store().fetch().await.expect("fetch");
    world
}

#[tokio::test]
async fn an_unused_folder_can_go_after_the_history_was_rewritten() {
    let world = with_two_commits().await;
    let folder = world.create().await;
    let used = world.create_for("feat/PAY-7").await;
    world.work(&used, "round.rs");

    rewrite(&world);

    assert_eq!(kept(&world, &used).await, Kept::Unpushed);
    assert!(world.remove(&folder).await.is_ok());
}

#[tokio::test]
async fn a_push_does_not_bring_back_what_the_remote_removed() {
    let world = with_two_commits().await;
    let folder = world.create().await;
    world.work(&folder, "round.rs");
    rewrite(&world);

    let pushed = world.push(&folder).await;

    let removed = GitError::Removed {
        count: 1,
        branch: folder.branch().to_string(),
        base: "main".to_string(),
    };
    assert_eq!(pushed, Err(removed));
    assert!(!world.has_branch("remote", folder.branch()));

    world.git_in(folder.path(), &["fetch", "--quiet"]);
    let again = world.push(&folder).await;
    assert!(matches!(again, Err(GitError::Removed { .. })));
    let words = ["rebase", "--quiet", "--onto", "origin/main", "HEAD~1"];
    world.git_in(folder.path(), &words);
    world.push(&folder).await.expect("only the story's own");
}

/// `main` has got a secret, and the story has merged it.
pub async fn with_unwanted(world: &World) -> WorkFolder {
    let folder = world.create().await;
    world.write("repo/unwanted", "x");
    world.git_in("repo", &["add", "."]);
    world.git_in("repo", &["commit", "--quiet", "-m", "unwanted"]);
    world.git_in("repo", &["push", "--quiet", "origin", "main"]);
    world.folders.store().fetch().await.expect("fetch");
    world.git_in(folder.path(), &["fetch", "--quiet"]);
    world.work(&folder, "round.rs");
    let merge = ["merge", "--quiet", "--no-edit", "origin/main"];
    world.git_in(folder.path(), &merge);
    folder
}

pub fn clean_main(world: &World) {
    world.git_in("repo", &["reset", "--quiet", "--hard", "HEAD~1"]);
    world.git_in("repo", &["push", "--quiet", "--force", "origin", "main"]);
}

/// The user's own fetch forgets where `main` was before.
#[tokio::test]
async fn no_command_in_the_work_folder_changes_what_was_removed() {
    let world = World::new().await;
    let folder = with_unwanted(&world).await;
    let git = |words: &[&str]| world.git_in(folder.path(), words);
    clean_main(&world);
    git(&["fetch", "--quiet", "--prune"]);
    git(&["reflog", "expire", "--expire=now", "--all"]);

    let pushed = world.push(&folder).await;

    let removed = GitError::Removed {
        count: 1,
        branch: folder.branch().to_string(),
        base: "main".to_string(),
    };
    assert_eq!(pushed, Err(removed.clone()));
    let mut world = world;
    world.start_again().await;
    assert_eq!(world.push(&folder).await, Err(removed), "it is remembered");
}

/// First `main` is cleaned, and then the other branches. In between, the store
/// has seen that one of them still has the secret.
#[tokio::test]
async fn what_was_removed_in_two_steps_does_not_come_back() {
    let delete = ["branch", "-D", BRANCH];
    let reset = ["branch", "--force", BRANCH, "main"];
    for second in [&delete[..], &reset] {
        let mut world = World::new().await;
        let folder = with_unwanted(&world).await;
        world.push(&folder).await.expect("push");
        clean_main(&world);
        world.folders.store().fetch().await.expect("fetch");
        world.work(&folder, "more.rs");
        world
            .push(&folder)
            .await
            .expect("it is at the remote still");
        world.git_in("remote", second);

        let removed = GitError::Removed {
            count: 1,
            branch: BRANCH.to_string(),
            base: "main".to_string(),
        };
        assert_eq!(world.push(&folder).await, Err(removed.clone()));
        world.start_again().await;
        assert_eq!(world.push(&folder).await, Err(removed), "{second:?}");
        let log = ["log", "--all", "--format=%s", "--", "unwanted"];
        assert_eq!(world.git_in("remote", &log), "");
    }
}

/// That a branch is gone is only a question, but this was more than that.
#[tokio::test]
async fn another_branch_that_had_it_for_longer_makes_no_difference() {
    for main_is_deleted in [false, true] {
        let world = World::new().await;
        let folder = with_unwanted(&world).await;
        world.git_in("remote", &["branch", "other", "main"]);
        clean_main(&world);
        let store = world.folders.store();
        store.fetch().await.expect("fetch");
        if main_is_deleted {
            world.git_in("remote", &["update-ref", "-d", "refs/heads/main"]);
            store.fetch().await.expect("fetch");
        }
        world.git_in("remote", &["branch", "-D", "other"]);

        let pushed = world.push(&folder).await;

        let is_removed = matches!(pushed, Err(GitError::Removed { .. }));
        assert!(is_removed, "{main_is_deleted}: {pushed:?}");
    }
}

#[tokio::test]
async fn what_the_same_branch_has_again_is_forgotten() {
    let world = World::new().await;
    let folder = with_unwanted(&world).await;
    let store = world.folders.store();
    let removed = || world.git_in(store.path(), &REMOVED);
    assert_eq!(removed(), "", "it only went forward");
    clean_main(&world);
    store.fetch().await.expect("fetch");
    assert_ne!(removed(), "");
    world.git_in("repo", &["reset", "--quiet", "--hard", "ORIG_HEAD"]);
    world.git_in("repo", &["push", "--quiet", "origin", "main"]);

    store.fetch().await.expect("fetch");

    assert_eq!(removed(), "");
    world.push(&folder).await.expect("push");
}

/// Read as text, both names are the same.
#[tokio::test]
async fn branches_with_names_that_are_no_text_stay_apart() {
    let world = World::new().await;
    let names = [&b"a\xff"[..], b"a\xfe"].map(OsStr::from_bytes);
    world.colleague_pushes("main");
    let git = |word: &str, name: &OsStr| {
        let words = ["branch".as_ref(), word.as_ref(), name, "main".as_ref()];
        let words = &words[..if word == "-D" { 3 } else { 4 }];
        assert!(world.try_git("remote", words).status.success());
    };
    for name in names {
        git("--force", name);
    }
    let back = ["update-ref", "refs/heads/main", "main~1"];
    world.git_in("remote", &back);
    let store = world.folders.store();
    store.fetch().await.expect("fetch");
    let theirs = world.commit_of("colleague", "HEAD");
    let folder = world.folders.create(BRANCH, &theirs).await;
    let folder = folder.expect("create").folder;
    world.work(&folder, "round.rs");
    for name in names {
        git("-D", name);
    }

    store.fetch().await.expect("both are gone");

    store.fetch().await.expect("again");
    let count = ["for-each-ref", "refs/remotes/origin/a*"];
    let known = world.try_git(folder.path(), &count).stdout;
    for name in names {
        let is_there = known.windows(2).any(|part| part == name.as_bytes());
        assert!(is_there, "{name:?} is missing in the clone");
    }
    let Err(GitError::Deleted(branches)) = world.push(&folder).await else {
        panic!("should ask");
    };
    let named: Vec<&str> = branches.iter().map(|one| one.name.as_str()).collect();
    assert_eq!(named, ["a\\xfe", "a\\xff"]);
    let ids = [theirs];
    let tip = world.commit_of(folder.path(), "HEAD");
    let pushed = world.folders.push(&folder, &tip, &ids, &[]).await;
    pushed.expect("the user agreed");
}

/// Asks for the commits of one deleted branch, and then pushes them.
async fn push_after_question(world: &World, folder: &WorkFolder, name: &str) {
    let pushed = world.push(folder).await;
    let Err(GitError::Deleted(branches)) = pushed else {
        panic!("should ask: {pushed:?}");
    };
    let names: Vec<&str> = branches.iter().map(|one| one.name.as_str()).collect();
    assert_eq!(names, [name]);
    let ids: Vec<Commit> = branches[0].commits.iter().map(|x| x.id.clone()).collect();
    let tip = world.commit_of(folder.path(), "HEAD");
    let pushed = world.folders.push(folder, &tip, &ids, &[]).await;
    pushed.expect("the user agreed");
}

/// The work folder was made from the branch of the story itself.
#[tokio::test]
async fn an_adopted_branch_needs_the_user_after_the_remote_deleted_it() {
    let world = World::new().await;
    let folder = world.pushed().await;
    world.remove(&folder).await.expect("remove");
    let folder = world.folders.adopt(folder.branch()).await.expect("adopt");
    world.git_in("remote", &["branch", "-D", folder.folder.branch()]);

    push_after_question(&world, &folder.folder, BRANCH).await;
}

/// After a merge, the remote often deletes the branch.
#[tokio::test]
async fn own_commits_need_the_user_after_the_remote_dropped_them() {
    let deleted = ["branch", "-D", BRANCH];
    let set_back = ["branch", "--force", BRANCH, "main"];
    for dropped in [&deleted[..], &set_back] {
        let world = World::new().await;
        let folder = world.pushed().await;
        world.git_in("remote", dropped);
        fs::write(folder.path().join("more.rs"), "x").expect("write");
        world.work(&folder, "more.rs");

        push_after_question(&world, &folder, BRANCH).await;

        world.work(&folder, "last.rs");
        world.push(&folder).await.expect("they are there again");
    }
}

/// The story is based on the branch `other` of a colleague, with one commit.
pub async fn based_on_another(world: &World) -> (WorkFolder, Commit) {
    world.git_in("remote", &["branch", "other", "main"]);
    let theirs = world.colleague_pushes("other");
    world.folders.store().fetch().await.expect("fetch");
    let created = world.folders.create(BRANCH, &theirs).await;
    let folder = created.expect("create").folder;
    world.work(&folder, "round.rs");
    (folder, theirs)
}

#[tokio::test]
async fn commits_of_a_deleted_branch_need_the_user() {
    let world = World::new().await;
    let (folder, theirs) = based_on_another(&world).await;
    world.git_in("remote", &["branch", "-D", "other"]);

    let Err(GitError::Deleted(branches)) = world.push(&folder).await else {
        panic!("should ask");
    };

    assert_eq!(branches.len(), 1);
    assert_eq!(branches[0].name, "other");
    let ids: Vec<Commit> = branches[0].commits.iter().map(|x| x.id.clone()).collect();
    assert_eq!(ids, [theirs]);
    assert_eq!(branches[0].commits[0].title, "other");
    let text = GitError::Deleted(branches).to_string();
    assert!(text.starts_with("1 commit comes from other,"), "{text}");
    let tip = world.commit_of(folder.path(), "HEAD");
    let push = async |agreed: &[Commit]| world.folders.push(&folder, &tip, agreed, &[]).await;
    let other = push(std::slice::from_ref(&tip)).await;
    assert!(matches!(other, Err(GitError::Deleted(_))));
    assert_eq!(push(&ids).await, Ok(()));
    // Now they are at the remote again.
    world.work(&folder, "more.rs");
    world.push(&folder).await.expect("no question any more");
}

/// Someone built on the story, and both were tidied up.
#[tokio::test]
async fn own_commits_are_asked_for_once() {
    let world = World::new().await;
    let folder = world.pushed().await;
    world.git_in("remote", &["branch", "other", BRANCH]);
    world.colleague_pushes("other");
    world.folders.store().fetch().await.expect("fetch");
    world.git_in("remote", &["branch", "-D", "other", BRANCH]);

    push_after_question(&world, &folder, BRANCH).await;
}

#[tokio::test]
async fn a_branch_that_was_merged_before_it_was_deleted_is_no_question() {
    let world = World::new().await;
    let (folder, _) = based_on_another(&world).await;
    world.git_in("remote", &["branch", "--force", "main", "other"]);
    world.git_in("remote", &["branch", "-D", "other"]);

    world.push(&folder).await.expect("push");
}

pub const REMOVED: [&str; 3] = [
    "for-each-ref",
    "--format=%(refname)",
    "refs/cruisectl/removed",
];

/// The program ended after a fetch, before it had compared the branches.
#[tokio::test]
async fn a_fetch_that_was_cut_off_is_compared_later() {
    let world = with_two_commits().await;
    let folder = world.create().await;
    world.work(&folder, "round.rs");
    let store = world.folders.store();
    let before = store.refs().await.expect("refs");
    fs::write(store.beside(".before"), with_end(before)).expect("write");
    rewrite(&world);
    let remote = world.path("remote");
    let words = [
        "fetch",
        "--quiet",
        remote.to_str().expect("text"),
        "+main:main",
    ];
    world.git_in(store.path(), &words);

    let pushed = world.push(&folder).await;

    assert!(
        matches!(pushed, Err(GitError::Removed { .. })),
        "{pushed:?}"
    );
}

#[tokio::test]
async fn nothing_is_remembered_for_ever() {
    let world = with_two_commits().await;
    let folder = world.create().await;
    world.work(&folder, "round.rs");
    rewrite(&world);
    let store = world.folders.store();
    store.fetch().await.expect("fetch");
    let name = world.git_in(store.path(), &REMOVED);
    let since = name.split('/').nth(3).expect("time");
    let now: i64 = since.parse().expect("number");
    let day = 24 * 60 * 60 * 1000;
    let tip = world.commit_of(folder.path(), "HEAD~1");
    let git = |words: &[&str]| world.git_in(store.path(), words);
    git(&["update-ref", "-d", &name]);
    for (age, is_kept) in [(89, true), (91, false)] {
        let older = name.replace(since, &(now - age * day).to_string());
        git(&["update-ref", &older, tip.as_str()]);

        store.fetch().await.expect("fetch");

        let expected = if is_kept { older.as_str() } else { "" };
        assert_eq!(git(&REMOVED), expected, "{age} days");
        git(&["update-ref", "-d", &older]);
    }
}
