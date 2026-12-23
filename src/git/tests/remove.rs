use std::fs;
use std::path::{Path, PathBuf};

use super::world::{BRANCH, World, has_sandbox};
use crate::git::{
    Address, Agreed, Busy, Commit, GitError, Ignored, Kept, Merged, Operation, WorkFolder,
};

/// Changes nothing if the work folder is still there with all its files.
pub async fn kept(world: &World, folder: &WorkFolder) -> Kept {
    let kept = world.remove(folder).await.expect_err("should stay");
    assert!(folder.path().join("total.rs").exists());
    kept
}

pub fn commit(world: &World, folder: &Path) {
    let words = ["commit", "--quiet", "--allow-empty", "-m", "mine"];
    world.git_in(folder, &words);
}

#[tokio::test]
async fn a_pushed_work_folder_goes_to_the_trash() {
    let world = World::new().await;
    let folder = world.pushed().await;
    let other = world.create_for("fix/PAY-7").await;

    let trashed = world.remove(&folder).await.expect("should remove");

    assert!(!folder.path().exists());
    assert!(trashed.path.join("round.rs").exists());
    assert_eq!(world.folders.list().await, Ok(vec![other]));
    assert_eq!(world.leftovers(), 0);
    let again = world.folders.adopt(BRANCH).await.expect("adopt").folder;
    assert_eq!(again, folder);
    assert!(again.path().join("round.rs").exists());
}

#[tokio::test]
async fn anything_that_is_not_committed_keeps_it() {
    let world = World::new().await;
    let folder = world.pushed().await;
    let git = |words: &[&str]| world.git_in(folder.path(), words);
    let file = |name: &str| folder.path().join(name);

    fs::write(file("total.rs"), "changed").expect("write");
    assert_eq!(kept(&world, &folder).await, Kept::Changes(1));

    // Only in the index: the file itself is as it was.
    git(&["add", "total.rs"]);
    fs::write(file("total.rs"), "one\n").expect("write");
    assert_eq!(kept(&world, &folder).await, Kept::Changes(1));
    git(&["reset", "--quiet"]);

    git(&["update-index", "--assume-unchanged", "total.rs"]);
    assert_eq!(kept(&world, &folder).await, Kept::Changes(1));
    git(&["update-index", "--no-assume-unchanged", "total.rs"]);

    fs::write(file("new.rs"), "new").expect("write");
    git(&["config", "status.showUntrackedFiles", "no"]);
    assert_eq!(kept(&world, &folder).await, Kept::Untracked(1));
    fs::remove_file(file("new.rs")).expect("delete");

    assert!(world.remove(&folder).await.is_ok());
}

#[tokio::test]
async fn ignored_files_are_shown_and_shown_again_if_they_change() {
    let world = World::new().await;
    let folder = world.pushed().await;
    let write = |name: &str| {
        let file = folder.path().join(name);
        fs::create_dir_all(file.parent().expect("folder")).expect("folder");
        fs::write(file, "x").expect("write");
    };
    write("target/pay");
    write("target/deep/pay");
    write("build.log");

    let Kept::Ignored(first) = kept(&world, &folder).await else {
        panic!("should name them");
    };
    assert_eq!(first.paths, ["build.log", "target/"].map(PathBuf::from));
    assert_eq!(first.count, 3);
    assert!(first.newest.is_some());

    // A new file in a folder that was agreed to, and then a changed one.
    write("target/notes.md");
    let remove = async |ignored: &Ignored| {
        let agreed = Agreed {
            ignored: Some(ignored.clone()),
            ..Agreed::default()
        };
        world.folders.remove(&folder, &agreed, None).await
    };
    let Err(Kept::Ignored(second)) = remove(&first).await else {
        panic!("should ask again");
    };
    assert_eq!(second.count, 4);
    write("target/notes.md");
    let Err(Kept::Ignored(third)) = remove(&second).await else {
        panic!("should ask again");
    };
    assert_eq!(third.count, 4);
    assert!(third.newest > second.newest);

    assert!(remove(&third).await.is_ok());
}

#[tokio::test]
async fn commits_that_the_remote_lacks_keep_it() {
    let world = World::new().await;
    let folder = world.create().await;
    world.work(&folder, "round.rs");
    assert_eq!(kept(&world, &folder).await, Kept::Unpushed, "never pushed");

    world.push(&folder).await.expect("push");
    world.work(&folder, "more.rs");
    assert_eq!(kept(&world, &folder).await, Kept::Unpushed, "one more");
    let tip = world.push(&folder).await.expect("push");

    // What the clone believes about the remote doesn't count.
    world.git_in("remote", &["branch", "-D", BRANCH]);
    let believed = format!("refs/remotes/origin/{BRANCH}");
    let words = ["update-ref", &believed, tip.as_str()];
    world.git_in(folder.path(), &words);
    assert_eq!(kept(&world, &folder).await, Kept::Unpushed, "deleted there");
}

#[tokio::test]
async fn a_merged_branch_may_be_gone_at_the_remote() {
    let world = World::new().await;
    let folder = world.pushed().await;
    let head = world.commit_of(folder.path(), "HEAD");
    world.git_in("remote", &["branch", "-D", BRANCH]);
    let remove = async |head| {
        let merged = Merged { head };
        let agreed = Agreed::default();
        world.folders.remove(&folder, &agreed, Some(&merged)).await
    };

    let other = world.commit_of("remote", "main");
    assert_eq!(remove(other).await, Err(Kept::Unpushed), "another commit");
    world.git_in(folder.path(), &["branch", "side"]);
    world.git_in(folder.path(), &["checkout", "--quiet", "side"]);
    world.work(&folder, "side.rs");
    let side = remove(head.clone()).await;
    assert_eq!(side, Err(Kept::Unpushed), "another branch");
    world.git_in(folder.path(), &["push", "--quiet", "origin", "side"]);

    assert!(remove(head).await.is_ok());
}

#[tokio::test]
async fn a_remote_that_is_further_has_everything() {
    let world = World::new().await;
    let folder = world.pushed().await;
    world.colleague_pushes(BRANCH);

    assert!(world.remove(&folder).await.is_ok());
}

#[tokio::test]
async fn a_remote_without_an_answer_keeps_it() {
    let world = World::new().await;
    let folder = world.pushed().await;
    fs::rename(world.path("remote"), world.path("away")).expect("move");

    let kept = kept(&world, &folder).await;

    assert!(
        matches!(kept, Kept::Unknown(GitError::Failed(_))),
        "{kept:?}"
    );
}

#[tokio::test]
async fn a_busy_work_folder_is_kept() {
    let world = World::new().await;
    let folder = world.pushed().await;
    let git = |words: &[&str]| world.git_in(folder.path(), words);

    git(&["bisect", "start"]);
    let bisect = Kept::Busy(Busy::Doing(Operation::Bisect));
    assert_eq!(kept(&world, &folder).await, bisect);
    git(&["bisect", "reset"]);

    let lock = folder.path().join(".git/index.lock");
    fs::write(&lock, "").expect("write");
    let running = Kept::Busy(Busy::GitRunning);
    assert_eq!(kept(&world, &folder).await, running);
    assert!(lock.exists(), "locks are never deleted");
    fs::remove_file(&lock).expect("delete");

    assert!(world.remove(&folder).await.is_ok());
}

/// After a conflict was solved with a plain commit, only the list of the
/// other commits is left.
#[tokio::test]
async fn a_series_of_commits_that_is_not_done_keeps_it() {
    let world = World::new().await;
    let folder = world.pushed().await;
    let git = |words: &[&str]| world.git_in(folder.path(), words);
    let write = |text: &str| fs::write(folder.path().join("total.rs"), text).expect("write");
    git(&["checkout", "--quiet", "-b", "other"]);
    for text in ["a", "b", "c"] {
        write(text);
        git(&["commit", "--quiet", "--all", "-m", text]);
    }
    git(&["push", "--quiet", "origin", "other"]);
    git(&["checkout", "--quiet", BRANCH]);
    write("mine");
    git(&["commit", "--quiet", "--all", "-m", "mine"]);
    let picked = world.try_git(folder.path(), &["cherry-pick", BRANCH, "other~1", "other"]);
    assert!(!picked.status.success(), "a conflict");
    write("solved");
    git(&["commit", "--quiet", "--all", "-m", "solved"]);
    assert!(!folder.path().join(".git/CHERRY_PICK_HEAD").exists());

    let series = Kept::Busy(Busy::Doing(Operation::Series));
    assert_eq!(kept(&world, &folder).await, series);
}

#[tokio::test]
async fn repos_inside_keep_it() {
    let world = World::new().await;
    let folder = world.pushed().await;
    let repos = |path: &str| Kept::Repos(vec![path.into()]);
    let inside = |name: &str| folder.path().join(name);

    // Git shows a new folder with nothing but this to nobody.
    world.git_in(folder.path(), &["init", "--quiet", "lib"]);
    commit(&world, &inside("lib"));
    fs::write(inside("lib/.git/HEAD"), "").expect("write");
    assert_eq!(kept(&world, &folder).await, repos("lib/.git"));
    fs::remove_dir_all(inside("lib")).expect("delete");

    world.git_in(folder.path(), &["init", "--quiet", "target/lib"]);
    assert_eq!(kept(&world, &folder).await, repos("target/lib/.git"));
    fs::remove_dir_all(inside("target")).expect("delete");

    world.git_in(folder.path(), &["init", "--quiet", "--bare", "target/b"]);
    assert_eq!(kept(&world, &folder).await, repos("target/b"));
    fs::remove_dir_all(inside("target")).expect("delete");

    let second = world.path("second");
    let second = second.to_str().expect("text");
    let words = ["worktree", "add", "--quiet", "--detach", second];
    world.git_in(folder.path(), &words);
    assert_eq!(kept(&world, &folder).await, repos(".git/worktrees/second"));
    let words = ["worktree", "remove", second];
    world.git_in(folder.path(), &words);

    assert!(world.remove(&folder).await.is_ok());
}

/// The files of the submodule are gone, but its commits are still there.
#[tokio::test]
async fn commits_in_a_submodule_that_was_put_away_keep_it() {
    let world = World::new().await;
    let folder = world.pushed().await;
    let git = |words: &[&str]| world.git_in(folder.path(), words);
    let allow = "protocol.file.allow=always";
    let remote = world.path("remote");
    let remote = remote.to_str().expect("text");
    git(&["-c", allow, "submodule", "--quiet", "add", remote, "lib"]);
    commit(&world, &folder.path().join("lib"));
    git(&["add", "lib"]);
    git(&["commit", "--quiet", "-m", "lib"]);
    world.push(&folder).await.expect("push");
    git(&["submodule", "--quiet", "deinit", "--force", "lib"]);

    let modules = Kept::Repos(vec![".git/modules/lib".into()]);
    assert_eq!(kept(&world, &folder).await, modules);
}

#[tokio::test]
async fn a_folder_that_nobody_can_read_keeps_it() {
    use std::os::unix::fs::PermissionsExt;
    if rustix::process::geteuid().is_root() {
        return;
    }
    let world = World::new().await;
    let folder = world.pushed().await;
    let closed = folder.path().join("closed");
    fs::create_dir(&closed).expect("folder");
    fs::write(closed.join("work.rs"), "x").expect("write");
    let mode = |mode| fs::set_permissions(&closed, fs::Permissions::from_mode(mode));
    mode(0o000).expect("close");

    let kept = kept(&world, &folder).await;

    mode(0o755).expect("open");
    assert!(matches!(kept, Kept::Unknown(_)), "{kept:?}");
}

/// The store was linked again with another address.
#[tokio::test]
async fn only_the_linked_remote_counts() {
    let mut world = World::new().await;
    let folder = world.pushed().await;
    world.git_in("", &["init", "--quiet", "--bare", "empty"]);
    let empty = world.path("empty");
    world.repo.address = Address::parse(empty.to_str().expect("text")).expect("address");
    world.link().await;

    assert_eq!(kept(&world, &folder).await, Kept::Unpushed);
}

/// The user has to agree to exactly these commits.
#[tokio::test]
async fn forgotten_commits_can_be_agreed_to() {
    let world = World::new().await;
    let folder = world.pushed().await;
    let git = |words: &[&str]| world.git_in(folder.path(), words);
    let first = world.work(&folder, "more.rs");
    git(&["commit", "--quiet", "--amend", "-m", "better"]);
    world.push(&folder).await.expect("push");
    let gone = world.work(&folder, "gone.rs");
    git(&["reset", "--quiet", "--hard", "HEAD~1"]);

    let Kept::Forgotten(forgotten) = kept(&world, &folder).await else {
        panic!("should name them");
    };

    assert_eq!((forgotten.count(), forgotten.agent.commits.len()), (2, 0));
    let of = |id| forgotten.own.iter().find(|commit| commit.id == id);
    let (first, gone) = (of(first).expect("first"), of(gone).expect("gone"));
    assert!(first.is_amended && !gone.is_amended);
    assert_eq!(
        (first.title.as_str(), gone.title.as_str()),
        ("more.rs", "gone.rs")
    );
    assert!(gone.date.is_some());

    let agree = |forgotten: Vec<Commit>| Agreed {
        forgotten,
        ..Agreed::default()
    };
    let remove = async |agreed: Agreed| world.folders.remove(&folder, &agreed, None).await;
    let some = remove(agree(vec![gone.id.clone()])).await;
    assert_eq!(some, Err(Kept::Forgotten(forgotten.clone())));
    let all: Vec<Commit> = forgotten.ids().cloned().collect();

    // Nobody agreed to one that came later, or to a stash.
    world.work(&folder, "later.rs");
    git(&["reset", "--quiet", "--hard", "HEAD~1"]);
    let again = remove(agree(all.clone())).await;
    let Err(Kept::Forgotten(again)) = again else {
        panic!("should ask again: {again:?}");
    };
    assert_eq!(again.count(), 3);
    let all: Vec<Commit> = again.ids().cloned().collect();
    fs::write(folder.path().join("total.rs"), "changed").expect("write");
    git(&["stash"]);
    assert_eq!(remove(agree(all.clone())).await, Err(Kept::Unpushed));
    git(&["stash", "drop"]);

    assert!(remove(agree(all)).await.is_ok());
}

#[tokio::test]
async fn forgotten_commits_of_the_agent_are_named_apart() {
    let world = World::new().await;
    if !has_sandbox(&world.git) {
        return;
    }
    let folder = world.pushed().await;
    let agent = world.prepare(&folder).await;
    let first = world.agent_work(&agent, "more.rs");
    world.agent_git(&agent, &["commit", "--quiet", "--amend", "-m", "better"]);
    world.folders.import(&folder).await.expect("import");
    world.push(&folder).await.expect("push");

    let Kept::Forgotten(forgotten) = kept(&world, &folder).await else {
        panic!("should name them");
    };

    assert_eq!(forgotten.own, []);
    assert_eq!(forgotten.count(), 1);
    assert_eq!(forgotten.agent.commits[0].id, first);
    assert!(forgotten.agent.commits[0].is_amended);
    let agreed = Agreed {
        forgotten: vec![first],
        ..Agreed::default()
    };
    assert!(world.folders.remove(&folder, &agreed, None).await.is_ok());
}
