//! Repos of other kinds than a usual clone.

use std::fs;
use std::process::Command;

use super::world::{BRANCH, World};
use crate::git::{Address, Commit, GitError, Kept, Store};

/// Everything from the start of a story to its end, with a store that is new.
async fn works(world: &mut World) {
    let _ = fs::remove_dir_all(world.path("data"));
    world.link().await;
    let store = world.folders.store();
    let base = store.tip("main").await.expect("answer").expect("tip");
    assert_eq!(world.commit_of("remote", "main"), base);
    assert!(!store.objects().join("info/alternates").exists());
    let created = world.folders.create(BRANCH, &base).await;
    let folder = created.expect("should create").folder;
    let commit = world.work(&folder, "round.rs");

    let state = world.folders.state(&folder, Some(&base)).await;
    let state = state.expect("state");
    assert_eq!((state.ahead, state.behind), (Some(1), Some(0)));
    assert_eq!(world.remove(&folder).await, Err(Kept::Unpushed));
    assert_eq!(world.push(&folder).await, Ok(commit.clone()));
    assert_eq!(world.commit_of("remote", BRANCH), commit);
    assert!(world.remove(&folder).await.is_ok());
}

fn commit(world: &World, folder: &str, name: &str) {
    world.write(&format!("{folder}/{name}"), name);
    world.git_in(folder, &["add", "."]);
    world.git_in(folder, &["commit", "--quiet", "-m", name]);
}

#[tokio::test]
async fn sha256_repos_work() {
    let init = [
        "init",
        "--quiet",
        "--initial-branch=main",
        "--object-format=sha256",
    ];
    works(&mut World::with_repo(&init).await).await;
}

#[tokio::test]
async fn repos_with_the_newer_store_for_branches_work() {
    let init = [
        "init",
        "--quiet",
        "--initial-branch=main",
        "--ref-format=reftable",
    ];
    let folder = tempfile::TempDir::new().expect("temp dir");
    let mut git = Command::new("git");
    let output = git.args(init).current_dir(folder.path()).output();
    if output.expect("git").status.success() {
        works(&mut World::with_repo(&init).await).await;
    }
}

#[tokio::test]
async fn bare_repos_and_other_places_for_the_git_folder_work() {
    let mut world = World::new().await;
    let git = |words: &[&str]| world.git_in("", words);
    git(&["clone", "--quiet", "--bare", "remote", "bare"]);
    let apart = "--separate-git-dir=data.git";
    git(&["clone", "--quiet", apart, "remote", "third"]);
    let words = ["worktree", "add", "--quiet", "--detach", "../second"];
    world.git_in("repo", &words);

    for name in ["bare", "second", "third"] {
        world.repo.path = world.path(name);
        works(&mut world).await;
        world.git_in("remote", &["branch", "-D", BRANCH]);
    }
}

/// Such a repo lacks a part of the history, so all comes from the remote.
#[tokio::test]
async fn shallow_and_partial_repos_work() {
    let mut world = World::new().await;
    commit(&world, "repo", "two.rs");
    commit(&world, "repo", "three.rs");
    world.git_in("repo", &["push", "--quiet", "origin", "main"]);
    world.git_in("remote", &["config", "uploadpack.allowFilter", "true"]);
    let address = format!("file://{}", world.path("remote").display());

    for kind in ["--depth=1", "--filter=blob:none"] {
        let words = ["clone", "--quiet", "--no-checkout", kind, &address, "part"];
        world.git_in("", &words);
        world.repo.path = world.path("part");
        works(&mut world).await;
        let history = ["rev-list", "--count", "main"];
        assert_eq!(world.git_in("data/git/stores/shop/pay", &history), "3");
        world.git_in("remote", &["branch", "-D", BRANCH]);
        fs::remove_dir_all(world.path("part")).expect("delete");
    }
}

#[tokio::test]
async fn a_repo_that_borrows_objects_or_lacks_some_works() {
    let mut world = World::new().await;
    world.git_in("", &["clone", "--quiet", "--shared", "repo", "shared"]);
    commit(&world, "shared", "mine.rs");
    world.repo.path = world.path("shared");
    works(&mut world).await;
    world.git_in("remote", &["branch", "-D", BRANCH]);

    fs::remove_file(world.path("shared/.git/objects/info/alternates")).expect("delete");
    works(&mut world).await;
}

#[tokio::test]
async fn only_what_the_user_lacks_is_loaded_and_only_the_remote_counts() {
    let mut world = World::new().await;
    world.git_in("repo", &["branch", "mine"]);
    commit(&world, "repo", "secret.rs");
    let unpushed = world.commit_of("repo", "main");
    let theirs = world.colleague_pushes("main");
    fs::remove_dir_all(world.path("data")).expect("delete");

    world.link().await;

    let store = world.folders.store();
    assert_eq!(store.tip("main").await, Ok(Some(theirs)));
    assert_eq!(store.tip("mine").await, Ok(None));
    let show = ["cat-file", "-e", unpushed.as_str()];
    let found = world.try_git("data/git/stores/shop/pay", &show);
    assert!(!found.status.success(), "a commit that only the user has");
    world.git_in("data/git/stores/shop/pay", &["fsck", "--strict"]);
}

#[tokio::test]
async fn an_empty_repo_and_an_empty_remote_have_no_base() {
    let mut world = World::new().await;
    world.git_in("", &["init", "--quiet", "--initial-branch=main", "empty"]);
    world.repo.path = world.path("empty");
    works(&mut world).await;

    world.git_in("", &["init", "--quiet", "--bare", "empty.git"]);
    let address = world.path("empty.git");
    world.repo.address = Address::parse(address.to_str().expect("text")).expect("address");
    fs::remove_dir_all(world.path("data")).expect("delete");
    world.link().await;
    assert_eq!(world.folders.store().tip("main").await, Ok(None));
    let base = Commit::parse(&"1".repeat(40)).expect("commit");
    let created = world.folders.create(BRANCH, &base).await;
    assert_eq!(created, Err(GitError::NoCommit(base.to_string())));
}

#[tokio::test]
async fn a_repo_has_to_be_linked_with_its_address() {
    let mut world = World::new().await;
    let data = world.path("data");
    let open = async |repo| Store::open(world.git.clone(), &data, repo).await.err();
    let not_linked = |name: &str| Some(GitError::NotLinked(name.to_string()));
    assert_eq!(open(&world.repo).await, None);

    let mut other = world.repo.clone();
    other.name = crate::git::RepoName::parse("shop/cart").expect("name");
    assert_eq!(open(&other).await, not_linked("shop/cart"));

    let mut other = world.repo.clone();
    other.address = Address::parse("git@example.invalid:shop/pay").expect("address");
    assert_eq!(open(&other).await, not_linked("shop/pay"));

    for name in ["home", "missing"] {
        world.repo.path = world.path(name);
        let error = Store::link(world.git.clone(), &data, &world.repo).await;
        assert_eq!(error.err(), Some(GitError::NotARepo(world.path(name))));
    }
}

/// Without an answer from the new address, the old one stays.
#[tokio::test]
async fn another_address_counts_once_it_works() {
    let world = World::new().await;
    let data = world.path("data");
    let mut repo = world.repo.clone();
    repo.address = Address::parse("/missing/repo").expect("address");

    let error = Store::link(world.git.clone(), &data, &repo).await.err();

    assert!(matches!(error, Some(GitError::Failed(_))), "{error:?}");
    let old = Store::open(world.git.clone(), &data, &world.repo).await;
    assert!(old.is_ok());
}

#[tokio::test]
async fn the_address_is_read_when_a_repo_is_linked() {
    let world = World::new().await;
    let read = async || world.git.address(&world.repo.path).await;
    let address = |text: &str| Ok(Some(Address::parse(text).expect("address")));
    let remote = world.path("remote");
    assert_eq!(read().await, address(remote.to_str().expect("text")));

    let set = |url: &str| world.git_in("repo", &["config", "remote.origin.pushurl", url]);
    set("git@example.invalid:shop/pay");
    assert_eq!(read().await, address("git@example.invalid:shop/pay"));
    set("ext::sh -c x");
    assert!(matches!(read().await, Err(GitError::Address(_))));
    set("https://alex:pass@example.invalid/pay");
    assert_eq!(read().await, Err(GitError::Password));

    world.git_in("repo", &["remote", "remove", "origin"]);
    assert_eq!(read().await, Ok(None));
}
