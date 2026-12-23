use std::ffi::OsStr;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use jiff::Timestamp;

use super::world::{BRANCH, World};
use crate::git::{Commit, GitError, Head, Operation, WorkFolder, WorkState};

async fn state(world: &World, folder: &WorkFolder) -> WorkState {
    let state = world.folders.state(folder, None).await;
    state.expect("should look")
}

#[tokio::test]
async fn a_new_work_folder_has_no_work() {
    let world = World::new().await;
    let folder = world.create().await;
    let base = world.commit_of("repo", "main");

    let state = world
        .folders
        .state(&folder, Some(&base))
        .await
        .expect("state");

    let committed = world.git_in("repo", &["show", "-s", "--format=%ct", "main"]);
    let committed = Timestamp::from_second(committed.parse().expect("number"));
    let expected = WorkState {
        head: Head::Branch(BRANCH.to_string()),
        commit: Some(base.clone()),
        doing: None,
        changed: 0,
        untracked: 0,
        repos: vec![],
        is_guarded: true,
        unseen: vec![],
        ahead: Some(0),
        behind: Some(0),
        last_change: committed.ok(),
    };
    assert_eq!(state, expected);
}

#[tokio::test]
async fn changes_and_commits_are_counted() {
    let world = World::new().await;
    let folder = world.create().await;
    let base = world.commit_of("repo", "main");
    world.work(&folder, "round.rs");
    world.work(&folder, "more.rs");
    let write = |name: &OsStr| fs::write(folder.path().join(name), "x").expect("write");
    write("total.rs".as_ref());
    write("staged.rs".as_ref());
    world.git_in(folder.path(), &["add", "staged.rs"]);
    fs::remove_file(folder.path().join("src/tax.rs")).expect("delete");
    write(OsStr::from_bytes(b"odd \xff\n-name"));
    write("build.log".as_ref());
    // A time that anyone can set doesn't count.
    let mut edited = fs::File::options();
    let edited = edited
        .write(true)
        .open(folder.path().join("total.rs"))
        .expect("open");
    let later = SystemTime::now() + Duration::from_secs(3600);
    edited.set_modified(later).expect("time");

    let state = world
        .folders
        .state(&folder, Some(&base))
        .await
        .expect("state");

    assert_eq!((state.changed, state.untracked), (3, 1));
    assert_eq!((state.ahead, state.behind), (Some(2), Some(0)));
    let age = Timestamp::now().duration_since(state.last_change.expect("time"));
    assert!(age.unsigned_abs() < Duration::from_secs(60), "{age:?}");
}

#[tokio::test]
async fn the_other_side_can_be_ahead_or_unknown() {
    let world = World::new().await;
    let folder = world.pushed().await;
    world.colleague_pushes(BRANCH);
    world.work(&folder, "mine.rs");
    let store = world.folders.store();
    store.fetch().await.expect("fetch");
    let tip = store.tip(BRANCH).await.expect("tip");

    let known = world
        .folders
        .state(&folder, tip.as_ref())
        .await
        .expect("state");
    let unknown = Commit::parse(&"1".repeat(40));
    let unknown = world
        .folders
        .state(&folder, unknown.as_ref())
        .await
        .expect("state");

    assert_eq!((known.ahead, known.behind), (Some(1), Some(1)));
    assert_eq!((unknown.ahead, unknown.behind), (None, None));
}

#[tokio::test]
async fn files_that_git_was_told_to_skip_count_as_changed() {
    let world = World::new().await;
    let folder = world.create().await;
    let hide = |how, file| world.git_in(folder.path(), &["update-index", how, file]);
    hide("--assume-unchanged", "total.rs");
    hide("--skip-worktree", "src/tax.rs");

    assert_eq!(state(&world, &folder).await.changed, 2);
}

#[tokio::test]
async fn repos_inside_of_the_work_folder_count() {
    let world = World::new().await;
    let folder = world.create().await;
    world.git_in(folder.path(), &["init", "--quiet", "src"]);
    assert_eq!(state(&world, &folder).await.changed, 1, "in a known folder");

    world.git_in(folder.path(), &["init", "--quiet", "new"]);
    world.git_in(
        folder.path().join("new"),
        &["commit", "--quiet", "--allow-empty", "-m", "x"],
    );
    let state = state(&world, &folder).await;
    let repos: Vec<_> = state.repos.iter().map(|repo| repo.path.as_path()).collect();
    assert_eq!(repos, ["new/.git", "src/.git"].map(Path::new));
    assert_eq!((state.changed, state.untracked), (1, 0), "only named");
}

#[tokio::test]
async fn a_submodule_counts_once_it_has_files() {
    let world = World::new().await;
    let commit = world.commit_of("repo", "main");
    let entry = format!("160000,{commit},lib");
    world.git_in("repo", &["update-index", "--add", "--cacheinfo", &entry]);
    world.git_in("repo", &["commit", "--quiet", "-m", "lib"]);
    world.git_in("repo", &["push", "--quiet", "origin", "main"]);
    world.folders.store().fetch().await.expect("fetch");
    let base = world.commit_of("remote", "main");
    let created = world.folders.create(BRANCH, &base).await.expect("create");
    assert_eq!(created.submodules, ["lib"].map(PathBuf::from));
    let folder = created.folder;
    assert_eq!(state(&world, &folder).await.changed, 0);

    let lib = folder.path().join("lib");
    fs::write(lib.join("new.rs"), "x").expect("write");
    assert_eq!(state(&world, &folder).await.changed, 1);

    let mode = |mode| fs::set_permissions(&lib, fs::Permissions::from_mode(mode));
    mode(0o000).expect("close");
    let closed = state(&world, &folder).await.changed;
    mode(0o755).expect("open");
    assert_eq!(closed, 1, "nobody knows what is in it");
}

#[tokio::test]
async fn a_head_without_the_branch_is_reported() {
    let world = World::new().await;
    let folder = world.create().await;
    let git = |words: &[&str]| world.git_in(folder.path(), words);

    git(&["checkout", "--quiet", "--detach"]);
    assert_eq!(state(&world, &folder).await.head, Head::Detached);

    git(&["checkout", "--quiet", "-b", "other"]);
    let other = Head::Branch("other".to_string());
    assert_eq!(state(&world, &folder).await.head, other);

    git(&["checkout", "--quiet", "--orphan", "fresh"]);
    let base = world.commit_of("repo", "main");
    let fresh = world
        .folders
        .state(&folder, Some(&base))
        .await
        .expect("state");
    assert_eq!((fresh.ahead, fresh.last_change.is_some()), (None, true));
}

#[tokio::test]
async fn operations_under_way_are_named() {
    let world = World::new().await;
    let folder = world.create().await;
    let git = |words: &[&str]| world.try_git(folder.path(), words);
    let write = |text: &str| fs::write(folder.path().join("total.rs"), text).expect("write");
    let commit = |text: &str| {
        write(text);
        git(&["commit", "--quiet", "--all", "-m", text]);
    };
    git(&["checkout", "--quiet", "-b", "other"]);
    commit("theirs");
    git(&["checkout", "--quiet", BRANCH]);
    commit("ours");
    commit("ours again");

    let cases = [
        (vec!["merge", "other"], Operation::Merge),
        (vec!["rebase", "other"], Operation::Rebase),
        (vec!["cherry-pick", "other"], Operation::CherryPick),
        (vec!["revert", "HEAD~1"], Operation::Revert),
        (vec!["bisect", "start"], Operation::Bisect),
    ];
    for (words, operation) in cases {
        git(&words);
        let state = state(&world, &folder).await;
        assert_eq!(state.doing, Some(operation), "{words:?}");
        let end = if operation == Operation::Bisect {
            "reset"
        } else {
            "--abort"
        };
        assert!(git(&[words[0], end]).status.success());
    }
    assert_eq!(state(&world, &folder).await.doing, None);
}

#[tokio::test]
async fn a_folder_that_is_no_clone_any_more_is_not_looked_at() {
    let world = World::new().await;
    let folder = world.create().await;
    let changed = Err(GitError::Changed(folder.path().to_path_buf()));
    let data = folder.path().join(".git");
    let away = world.path("away");

    // Another repo in its place, by a link of Git and one of the disk.
    fs::rename(&data, &away).expect("move");
    let other = format!("gitdir: {}\n", world.path("repo/.git").display());
    fs::write(&data, other).expect("write");
    assert_eq!(world.folders.state(&folder, None).await, changed);
    fs::remove_file(&data).expect("delete");
    symlink(world.path("repo/.git"), &data).expect("link");
    assert_eq!(world.folders.state(&folder, None).await, changed);
    fs::remove_file(&data).expect("delete");

    let mode = rustix::fs::Mode::RUSR | rustix::fs::Mode::WUSR;
    let kind = rustix::fs::FileType::Fifo;
    rustix::fs::mknodat(rustix::fs::CWD, &data, kind, mode, 0).expect("pipe");
    assert_eq!(world.folders.state(&folder, None).await, changed, "a pipe");
    fs::remove_file(&data).expect("delete");
    fs::rename(&away, &data).expect("move");

    // Branches that are stored in another way would not be seen.
    fs::create_dir(data.join("reftable")).expect("folder");
    assert_eq!(world.folders.state(&folder, None).await, changed);
    fs::remove_dir(data.join("reftable")).expect("delete");

    let moved = world.path("moved");
    fs::rename(folder.path(), &moved).expect("move");
    symlink(&moved, folder.path()).expect("link");
    assert_eq!(world.folders.state(&folder, None).await, changed);
    assert!(world.remove(&folder).await.is_err());
    assert!(moved.join("total.rs").exists());
}

/// Whatever holds up Git. The time in this test runs as fast as it can.
#[tokio::test]
async fn an_answer_takes_ten_seconds_at_most() {
    let world = World::new().await;
    let folder = world.create().await;
    tokio::time::pause();
    let start = tokio::time::Instant::now();

    let state = world.folders.state(&folder, None).await;

    assert_eq!(state, Err(GitError::TimedOut));
    assert_eq!(start.elapsed().as_secs(), 10);
}
