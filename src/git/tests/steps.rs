//! What the automatic loop asks about a work folder between its steps.

use std::fs;

use super::finish::in_conflict;
use super::story::Story;
use super::world::{BRANCH, World};
use crate::git::{Address, AgreedFiles, GitError, Refused, Repo, RepoName};

#[tokio::test]
async fn the_newest_commit_is_told_with_its_parents_and_files() {
    let (story, ours, main) = in_conflict().await;
    let folders = &story.world.folders;
    let before = folders.newest(&story.folder).await.expect("a look");
    assert_eq!(
        (&before.commit, &before.tree),
        (&ours, &story.tree_of(&ours))
    );
    assert_eq!(before.parents, std::slice::from_ref(&story.start));

    story.write("total.rs", "ours\ntheirs\n");
    let merge = story.finish(&ours, &main).await.expect("finish");

    let after = folders.newest(&story.folder).await.expect("a look");
    assert_eq!(Some(after.commit), merge.commit);
    assert_eq!(after.parents, [ours, main]);
    assert_eq!(after.tree, merge.tree);
}

#[tokio::test]
async fn a_look_at_the_newest_commit_leaves_a_half_merge_as_it_is() {
    let (story, ours, _) = in_conflict().await;
    let files = story.read("total.rs");
    let newest = story.world.folders.newest(&story.folder).await;
    assert_eq!(newest.expect("a look").commit, ours);
    assert_eq!(story.read("total.rs"), files);
    let half = story.world.folders.half_merge(&story.folder).await;
    assert!(half.expect("a look").is_some());
}

#[tokio::test]
async fn a_folder_is_found_by_its_branch() {
    let world = World::new().await;
    assert_eq!(world.folders.find(BRANCH).await, Ok(None));
    let folder = world.create().await;
    assert_eq!(world.folders.find(BRANCH).await, Ok(Some(folder.clone())));
    assert_eq!(world.folders.find("feat/other").await, Ok(None));

    // It is there, but nobody knows what it is.
    fs::remove_dir_all(folder.path().join(".git")).expect("delete");
    let changed = GitError::Changed(folder.path().to_path_buf());
    assert_eq!(world.folders.find(BRANCH).await, Err(changed));
}

fn only(tested: crate::git::Tree) -> AgreedFiles {
    AgreedFiles {
        tested: Some(tested),
        ..AgreedFiles::default()
    }
}

/// Someone saves a file after the tests ran.
#[tokio::test]
async fn files_that_nobody_has_tested_are_not_committed() {
    let story = Story::new().await;
    story.write("new.rs", "tested\n");
    let tested = only(story.tree().await);
    story.write("new.rs", "not tested\n");

    let refused = story.commit_with(&story.start, &tested).await;

    assert_eq!(refused, Err(Refused::NotTested.into()));
    assert_eq!(story.head(), story.start);
    story.write("new.rs", "tested\n");
    let committed = story.commit_with(&story.start, &tested).await;
    assert!(committed.expect("should commit").commit.is_some());
}

#[tokio::test]
async fn a_merge_ends_only_with_the_files_that_were_tested() {
    let (story, ours, main) = in_conflict().await;
    story.write("total.rs", "ours\ntheirs\n");
    let tested = only(story.tree().await);
    story.write("mine.rs", "not tested\n");

    let refused = story.finish_with(&ours, &main, &tested).await;

    assert_eq!(refused, Err(Refused::NotTested.into()));
    assert_eq!(story.head(), ours);
    story.write("mine.rs", "mine\n");
    let finished = story.finish_with(&ours, &main, &tested).await;
    assert!(finished.expect("should finish").commit.is_some());
}

#[tokio::test]
async fn all_files_of_a_commit_of_main_are_named() {
    let world = World::new().await;
    let main = world.commit_of("remote", "main");
    let files = world.folders.store().paths_at(&main).await;
    let expected = [".gitignore", "src/tax.rs", "total.rs"].map(String::from);
    assert_eq!(files, Ok(expected.to_vec()));

    // A submodule is no file.
    let gitlink = format!("160000,{main},vendor");
    let words = ["update-index", "--add", "--cacheinfo", &gitlink];
    world.git_in("repo", &words);
    world.git_in("repo", &["commit", "--quiet", "-m", "more"]);
    world.git_in("repo", &["push", "--quiet", "origin", "main"]);
    let store = world.folders.store();
    store.fetch().await.expect("fetch");
    let main = world.commit_of("remote", "main");
    assert_eq!(store.paths_at(&main).await, Ok(expected.to_vec()));
}

#[tokio::test]
async fn a_repo_is_linked_with_what_its_folder_and_its_remote_say() {
    let world = World::new().await;
    world.git_in("remote", &["branch", "trunk", "main"]);
    world.git_in("remote", &["symbolic-ref", "HEAD", "refs/heads/trunk"]);
    let (name, path) = (RepoName::parse("shop/pay"), world.path("repo"));
    let data = world.path("data");
    let found = Repo::find(&world.git, &data, name.expect("name"), path).await;
    let expected = Repo {
        default_branch: "trunk".to_string(),
        ..world.repo.clone()
    };
    assert_eq!(found, Ok(expected));
    assert_eq!(world.leftovers(), 0);
}

#[tokio::test]
async fn a_folder_without_a_remote_is_no_repo_to_link() {
    let world = World::new().await;
    world.git_in("repo", &["remote", "remove", "origin"]);
    let name = RepoName::parse("shop/pay").expect("name");
    let found = Repo::find(&world.git, &world.path("data"), name, world.path("repo")).await;
    assert_eq!(found, Err(GitError::Address("it has no remote origin")));
}

#[test]
fn an_address_says_which_repo_it_is_of() {
    let leads_to = |address: &str| Address::parse(address).expect(address).is_of("shop/pay");
    for address in [
        "https://github.com/shop/pay.git",
        "https://github.com/Shop/Pay",
        "https://github.com/shop/pay/",
        "git@github.com:shop/pay.git",
        "work:shop/pay",
        "ssh://git@github.com:22/shop/pay.git",
        "/srv/git/shop/pay",
    ] {
        assert!(leads_to(address), "{address}");
    }
    for address in [
        "https://github.com/robin/pay.git",
        "https://github.com/shop/pay-old",
        "git@github.com:workshop/pay.git",
        "https://github.com/shop/pay/more",
        "github:pay",
    ] {
        assert!(!leads_to(address), "{address}");
    }
}
