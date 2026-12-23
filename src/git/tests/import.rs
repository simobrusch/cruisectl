//! The commits of an agent get into the work folder of the user.

use std::fs;

use super::world::{BRANCH, World, has_sandbox};
use crate::git::{Busy, GitError, Imported, Operation};

#[tokio::test]
async fn commits_of_the_agent_are_taken_over() {
    let world = World::new().await;
    let folder = world.create().await;
    let from = world.commit_of(folder.path(), "HEAD");
    assert_eq!(world.folders.import(&folder).await, Ok(Imported::Nothing));
    if !has_sandbox(&world.git) {
        return;
    }
    let agent = world.prepare(&folder).await;
    assert_eq!(world.folders.import(&folder).await, Ok(Imported::Nothing));
    world.agent_work(&agent, "round.rs");
    let to = world.agent_work(&agent, "more.rs");
    fs::write(folder.path().join("total.rs"), "not committed").expect("write");

    let imported = world.folders.import(&folder).await;

    let to_both = to.clone();
    assert_eq!(imported, Ok(Imported::Commits { from, to }));
    let git = |words: &[&str]| world.git_in(folder.path(), words);
    assert_eq!(world.commit_of(folder.path(), BRANCH), to_both);
    assert_eq!(git(&["status", "--porcelain"]), "M total.rs");
    git(&["fsck", "--strict"]);
    assert_eq!(git(&["for-each-ref", "refs/agent"]), "");
    assert_eq!(world.folders.import(&folder).await, Ok(Imported::Nothing));
    let state = world.folders.state(&folder, None).await.expect("state");
    assert_eq!((state.changed, state.untracked), (1, 0));
    assert_eq!(world.push(&folder).await, Ok(to_both), "it can be pushed");
    assert_eq!(world.leftovers(), 0);
}

#[tokio::test]
async fn only_the_branch_of_the_story_is_taken_over() {
    let world = World::new().await;
    if !has_sandbox(&world.git) {
        return;
    }
    let folder = world.create().await;
    let agent = world.prepare(&folder).await;
    let ask = |words: &[&str]| world.agent_git(&agent, words);
    ask(&["checkout", "--quiet", "-b", "side"]);
    let side = world.agent_work(&agent, "side.rs");
    ask(&["tag", "v1"]);

    let imported = world.folders.import(&folder).await;

    assert_eq!(imported, Ok(Imported::Nothing));
    let there = ["cat-file", "-e", side.as_str()];
    assert!(!world.try_git(folder.path(), &there).status.success());

    ask(&["symbolic-ref", &format!("refs/heads/{BRANCH}"), "HEAD"]);
    ask(&["symbolic-ref", "HEAD", "refs/heads/side"]);
    let symbolic = Err(GitError::Symbolic(BRANCH.to_string()));
    assert_eq!(world.folders.import(&folder).await, symbolic);
}

#[tokio::test]
async fn commits_of_the_user_are_never_replaced() {
    let world = World::new().await;
    if !has_sandbox(&world.git) {
        return;
    }
    let folder = world.create().await;
    let agent = world.prepare(&folder).await;
    let theirs = world.agent_work(&agent, "round.rs");
    let ours = world.work(&folder, "mine.rs");

    let imported = world.folders.import(&folder).await;

    let diverged = Imported::Diverged {
        ours: ours.clone(),
        theirs: theirs.clone(),
    };
    assert_eq!(imported, Ok(diverged));
    assert_eq!(world.commit_of(folder.path(), BRANCH), ours);
    let next = world.folders.prepare_agent(&folder).await;
    assert_eq!(next, Err(GitError::AgentWork));

    // The user can merge it.
    world.git_in(folder.path(), &["stash", "--include-untracked", "--quiet"]);
    let merge = ["merge", "--quiet", "-m", "both", "refs/agent/head"];
    world.git_in(folder.path(), &merge);
    world.git_in(folder.path(), &["stash", "drop", "--quiet"]);
    assert_eq!(world.folders.import(&folder).await, Ok(Imported::Nothing));
    world.prepare(&folder).await;
    let left = world.git_in(folder.path(), &["for-each-ref", "refs/agent"]);
    assert_eq!(left, "");
}

/// It amends a commit that was imported before.
#[tokio::test]
async fn a_rewritten_commit_is_named_and_not_taken() {
    let world = World::new().await;
    if !has_sandbox(&world.git) {
        return;
    }
    let folder = world.create().await;
    let agent = world.prepare(&folder).await;
    let first = world.agent_work(&agent, "round.rs");
    world.folders.import(&folder).await.expect("import");
    world.agent_git(&agent, &["commit", "--quiet", "--amend", "-m", "better"]);

    let imported = world.folders.import(&folder).await;

    assert!(matches!(imported, Ok(Imported::Diverged { ours, .. }) if ours == first));
    world.folders.put_agent_aside(BRANCH).await.expect("aside");
    let left = world.git_in(folder.path(), &["for-each-ref", "refs/agent"]);
    assert_eq!(left, "");
}

/// There is nothing to send then.
#[tokio::test]
async fn commits_that_are_at_the_remote_already_are_taken_over() {
    let world = World::new().await;
    if !has_sandbox(&world.git) {
        return;
    }
    let folder = world.pushed().await;
    let agent = world.prepare(&folder).await;
    let theirs = world.colleague_pushes(BRANCH);
    world.folders.store().fetch().await.expect("fetch");
    world.agent_git(&agent, &["reset", "--quiet", "--hard", theirs.as_str()]);

    let imported = world.folders.import(&folder).await;

    assert!(matches!(imported, Ok(Imported::Commits { to, .. }) if to == theirs));
    assert_eq!(world.git_in(folder.path(), &["status", "--porcelain"]), "");
}

#[tokio::test]
async fn nothing_is_imported_while_the_user_is_busy() {
    let world = World::new().await;
    if !has_sandbox(&world.git) {
        return;
    }
    let folder = world.create().await;
    let agent = world.prepare(&folder).await;
    world.agent_work(&agent, "round.rs");
    let git = |words: &[&str]| world.git_in(folder.path(), words);

    git(&["bisect", "start"]);
    let bisect = Busy::Doing(Operation::Bisect);
    let imported = world.folders.import(&folder).await;
    assert_eq!(imported, Err(GitError::Busy(bisect)));
    git(&["bisect", "reset"]);

    // The index is for another branch, so only the branch moves.
    git(&["checkout", "--quiet", "-b", "other"]);
    let before = git(&["ls-files", "--stage"]);
    let imported = world.folders.import(&folder).await;
    assert!(matches!(imported, Ok(Imported::Commits { .. })));
    assert_eq!(git(&["ls-files", "--stage"]), before);
}

/// Nobody could tell later what it was.
#[tokio::test]
async fn staged_changes_stop_the_import() {
    let world = World::new().await;
    if !has_sandbox(&world.git) {
        return;
    }
    let folder = world.create().await;
    let agent = world.prepare(&folder).await;
    let theirs = world.agent_work(&agent, "round.rs");
    let git = |words: &[&str]| world.git_in(folder.path(), words);
    let before = world.commit_of(folder.path(), BRANCH);
    fs::write(folder.path().join("total.rs"), "staged").expect("write");
    git(&["add", "total.rs"]);
    fs::write(folder.path().join("total.rs"), "later").expect("write");

    let imported = world.folders.import(&folder).await;

    let staged = GitError::Staged(vec!["total.rs".into()]);
    assert!(
        staged
            .to_string()
            .starts_with("You have staged changes. Commit or unstage them first.")
    );
    assert_eq!(imported, Err(staged));
    assert_eq!(world.commit_of(folder.path(), BRANCH), before);
    assert_eq!(git(&["show", ":total.rs"]), "staged");
    let there = world.agent_git(&agent, &["rev-parse", "HEAD"]);
    assert_eq!(there, theirs.as_str());

    git(&["reset", "--quiet"]);
    let imported = world.folders.import(&folder).await;
    assert!(matches!(imported, Ok(Imported::Commits { to, .. }) if to == theirs));
}
