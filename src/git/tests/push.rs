use std::fs;

use super::world::{BRANCH, World};
use crate::git::{Busy, GitError, Operation};

#[tokio::test]
async fn one_branch_goes_to_its_own_name() {
    let world = World::new().await;
    let folder = world.create().await;
    let commit = world.work(&folder, "round.rs");
    let git = |words: &[&str]| world.git_in(folder.path(), words);
    git(&["branch", "other"]);
    git(&["tag", "-a", "v1", "-m", "v1"]);
    world.append("home/settings", "[push]\nfollowTags = true\n");
    let main = world.commit_of("remote", "main");

    assert_eq!(world.push(&folder).await, Ok(commit.clone()));

    let format = "--format=%(refname) %(objectname)";
    let refs = world.git_in("remote", &["for-each-ref", format]);
    let expected = format!("refs/heads/{BRANCH} {commit}\nrefs/heads/main {main}");
    assert_eq!(refs, expected);
    let known = world.folders.store().tip(BRANCH).await;
    assert_eq!(known, Ok(Some(commit.clone())), "without a fetch");
    assert_eq!(world.push(&folder).await, Ok(commit), "nothing new");
    let more = world.work(&folder, "more.rs");
    assert_eq!(world.push(&folder).await, Ok(more), "on top of it");
    assert_eq!(world.leftovers(), 0);
}

#[tokio::test]
async fn only_new_commits_cross_the_border() {
    let world = World::new().await;
    let folder = world.create().await;
    let base = world.commit_of("remote", "main");

    assert_eq!(world.push(&folder).await, Ok(base), "no commit at all");

    assert!(world.has_branch("remote", BRANCH));
}

#[tokio::test]
async fn other_commits_at_the_remote_are_never_replaced() {
    let world = World::new().await;
    let folder = world.pushed().await;
    let theirs = world.colleague_pushes(BRANCH);
    world.work(&folder, "more.rs");

    let error = world.push(&folder).await;

    assert!(
        matches!(&error, Err(GitError::Rejected(why)) if why.contains("non-fast-forward")),
        "{error:?}"
    );
    assert_eq!(world.commit_of("remote", BRANCH), theirs);
}

/// Someone amended the commit on another computer. The old one can't come back,
/// since the remote doesn't take the branch.
#[tokio::test]
async fn a_branch_that_was_rewritten_elsewhere_is_no_question() {
    let world = World::new().await;
    let folder = world.pushed().await;
    let git = |words: &[&str]| world.git_in("other", words);
    world.git_in(
        "",
        &["clone", "--quiet", "--branch", BRANCH, "remote", "other"],
    );
    git(&["commit", "--quiet", "--amend", "-m", "better"]);
    git(&["push", "--quiet", "--force", "origin", BRANCH]);
    world.work(&folder, "more.rs");

    let pushed = world.push(&folder).await;

    assert!(matches!(pushed, Err(GitError::Rejected(_))), "{pushed:?}");
}

#[tokio::test]
async fn a_refusal_of_the_remote_is_passed_on() {
    let world = World::new().await;
    let folder = world.create().await;
    world.work(&folder, "round.rs");
    world.script("remote/hooks/pre-receive", "echo 'no way'; exit 1");

    let error = world.push(&folder).await.expect_err("refused");

    let why = "[remote rejected] (pre-receive hook declined)".to_string();
    assert_eq!(error, GitError::Rejected(why));
}

#[tokio::test]
async fn the_default_branch_is_never_pushed() {
    let mut world = World::new().await;
    let folder = world.create().await;
    world.work(&folder, "round.rs");
    let protected = Err(GitError::Protected(BRANCH.to_string()));

    // The remote knows best, even if it changed after the repo was linked.
    world.git_in("remote", &["branch", BRANCH, "main"]);
    let name = format!("refs/heads/{BRANCH}");
    world.git_in("remote", &["symbolic-ref", "HEAD", &name]);
    assert_eq!(world.push(&folder).await, protected);

    world.git_in("remote", &["symbolic-ref", "HEAD", "refs/heads/main"]);
    world.repo.default_branch = BRANCH.to_string();
    world.start_again().await;
    assert_eq!(world.push(&folder).await, protected);
}

#[tokio::test]
async fn an_empty_remote_gets_nothing() {
    let world = World::new().await;
    let folder = world.create().await;
    world.work(&folder, "round.rs");
    world.git_in("remote", &["update-ref", "-d", "refs/heads/main"]);

    let error = world.push(&folder).await;

    assert!(error.is_err(), "it would become the default branch");
    assert!(!world.has_branch("remote", BRANCH));
}

#[tokio::test]
async fn only_the_commit_that_was_shown_is_pushed() {
    let world = World::new().await;
    let folder = world.create().await;
    let shown = world.work(&folder, "round.rs");
    let git = |words: &[&str]| world.git_in(folder.path(), words);

    world.work(&folder, "secret.rs");
    let pushed = world.folders.push(&folder, &shown, &[], &[]).await;
    assert_eq!(pushed, Err(GitError::BranchMoved));

    // What is checked out is not the branch of the story.
    git(&["checkout", "--quiet", "--detach"]);
    world.work(&folder, "more.rs");
    assert_eq!(world.push(&folder).await, Err(GitError::BranchMoved));
    git(&["checkout", "--quiet", "-b", "other"]);
    assert_eq!(world.push(&folder).await, Err(GitError::BranchMoved));
    git(&["checkout", "--quiet", BRANCH]);

    git(&["bisect", "start"]);
    let bisect = Busy::Doing(Operation::Bisect);
    assert_eq!(world.push(&folder).await, Err(GitError::Busy(bisect)));
    git(&["bisect", "reset"]);

    assert!(!world.has_branch("remote", BRANCH));
    let path = folder.path().to_path_buf();
    fs::remove_dir_all(&path).expect("delete");
    let gone = world.folders.push(&folder, &shown, &[], &[]).await;
    assert_eq!(gone, Err(GitError::Missing(path)));
}

#[tokio::test]
async fn a_branch_that_leads_to_another_one_is_refused() {
    let world = World::new().await;
    let folder = world.create().await;
    world.git_in(folder.path(), &["checkout", "--quiet", "-b", "other"]);
    world.work(&folder, "other.rs");
    let name = format!("refs/heads/{BRANCH}");
    let words = ["symbolic-ref", &name, "refs/heads/other"];
    world.git_in(folder.path(), &words);

    let error = world.push(&folder).await;

    assert_eq!(error, Err(GitError::Symbolic(BRANCH.to_string())));
    assert!(!world.has_branch("remote", BRANCH));
}

#[tokio::test]
async fn new_versions_of_files_with_a_filter_are_not_pushed() {
    let mut world = World::new().await;
    world.write("repo/.gitattributes", "*.bin filter=lfs -text\n");
    world.write("repo/old.bin", "pointer\n");
    world.git_in("repo", &["add", "."]);
    world.git_in("repo", &["commit", "--quiet", "-m", "lfs"]);
    world.git_in("repo", &["push", "--quiet", "origin", "main"]);
    world.link().await;
    let base = world.commit_of("remote", "main");
    let created = world.folders.create(BRANCH, &base).await.expect("create");
    assert!(created.has_filters);
    let folder = created.folder;

    world.work(&folder, "round.rs");
    world.push(&folder).await.expect("no such file");

    world.work(&folder, "new.bin");
    let refused = Err(GitError::NeedsFilter("new.bin".into()));
    assert_eq!(world.push(&folder).await, refused);

    // Later commits don't change what an earlier one had.
    fs::write(folder.path().join(".gitattributes"), "").expect("write");
    let all = ["commit", "--quiet", "--all", "-m", "no more"];
    world.git_in(folder.path(), &all);
    assert_eq!(world.push(&folder).await, refused);
}

#[tokio::test]
async fn a_merge_of_the_base_with_filtered_files_is_fine() {
    let world = World::new().await;
    let folder = world.pushed().await;
    world.write("repo/.gitattributes", "*.bin filter=lfs\n");
    world.write("repo/new.bin", "pointer\n");
    world.git_in("repo", &["add", "."]);
    world.git_in("repo", &["commit", "--quiet", "-m", "lfs"]);
    world.git_in("repo", &["push", "--quiet", "origin", "main"]);
    // By hand, so the store doesn't know these commits yet.
    world.git_in(folder.path(), &["fetch", "--quiet"]);
    world.git_in(folder.path(), &["merge", "--quiet", "origin/main"]);

    assert!(world.push(&folder).await.is_ok());
}
