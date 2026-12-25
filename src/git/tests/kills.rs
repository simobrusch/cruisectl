//! The program is killed at any moment and then starts again.

use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

use jiff::Timestamp;

use super::world::{BRANCH, World, environment};
use crate::git::program::Times;
use crate::git::{AgentGit, Agreed, Git, GitError, Repo, Store, Taken, WorkFolder, WorkFolders};

const ROOT: &str = "CRUISECTL_TEST_ROOT";
const ADDRESS: &str = "CRUISECTL_TEST_ADDRESS";

/// Runs in a process of its own, which `a_kill_at_any_moment` ends.
#[tokio::test]
async fn work_until_killed() {
    let (Some(root), Ok(address)) = (std::env::var_os(ROOT), std::env::var(ADDRESS)) else {
        return;
    };
    let root = std::path::PathBuf::from(root);
    let git = Git::with_environment(environment(&root, &[]), Times::default());
    let git = git.await.expect("git");
    let repo = Repo {
        name: crate::git::RepoName::parse("shop/pay").expect("name"),
        path: root.join("repo"),
        address: crate::git::Address::parse(&address).expect("address"),
        default_branch: "main".to_string(),
    };
    let store = Store::link(git, &root.join("data"), &repo).await;
    let folders = WorkFolders::new(store.expect("link"));
    loop {
        let base = folders.store().tip("main").await.expect("tip");
        let base = base.expect("commit");
        let folder = match folders.create(BRANCH, &base).await {
            Ok(created) => created.folder,
            Err(GitError::Taken(Taken::WorkFolder(folder))) => folder,
            Err(GitError::Taken(Taken::Branch(_))) => {
                folders.adopt(BRANCH).await.expect("adopt").folder
            }
            Err(error) => panic!("{error}"),
        };
        let has_agent = folders.store().git.has_sandbox();
        if has_agent {
            let agent = folders.prepare_agent(&folder).await.expect("prepare");
            agent_commits(&root, &agent);
            folders.import(&folder).await.expect("import");
        }
        let state = folders.state(&folder, None).await.expect("state");
        let tip = state.commit.expect("commit");
        folders.push(&folder, &tip, &[], &[]).await.expect("push");
        let trashed = folders
            .remove(&folder, &Agreed::default(), None)
            .await
            .expect("remove");
        let folder = folders.restore(&trashed).await.expect("restore");
        let trashed = folders
            .remove(&folder, &Agreed::default(), None)
            .await
            .expect("remove");
        let later = trashed.since + Duration::from_secs(15 * 24 * 60 * 60);
        folders.clean_up(later).await.expect("clean up");
    }
}

/// Without a sandbox, so that it isn't cut off with this process.
fn agent_commits(root: &Path, agent: &AgentGit) {
    let mut git = Command::new("git");
    git.env_clear().envs(environment(root, &[]));
    git.env("GIT_DIR", &agent.git)
        .env("GIT_WORK_TREE", &agent.folder);
    git.args(["commit", "--quiet", "--allow-empty", "-m", "work"]);
    assert!(git.status().expect("git").success());
}

/// The kill can have cut off a push. Nobody knows then whether the remote had it,
/// so the user is asked, but only about this branch.
async fn push(world: &World, folder: &WorkFolder) {
    let branches = match world.push(folder).await {
        Err(GitError::Deleted(branches)) => branches,
        pushed => return drop(pushed.expect("push")),
    };
    let names: Vec<&str> = branches.iter().map(|one| one.name.as_str()).collect();
    assert_eq!(names, [BRANCH]);
    let commits = branches.iter().flat_map(|one| &one.commits);
    let agreed: Vec<_> = commits.map(|commit| commit.id.clone()).collect();
    let tip = world.commit_of(folder.path(), "HEAD");
    let pushed = world.folders.push(folder, &tip, &agreed, &[]).await;
    pushed.expect("push with a yes");
}

#[tokio::test]
async fn a_kill_at_any_moment_leaves_nothing_half_done() {
    let mut world = World::new().await;
    for number in 0..200 {
        world.write(&format!("repo/files/{number}.rs"), "text\n");
    }
    world.git_in("repo", &["add", "."]);
    world.git_in("repo", &["commit", "--quiet", "-m", "many files"]);
    world.git_in("repo", &["push", "--quiet", "origin", "main"]);
    let program = std::env::current_exe().expect("this test");

    for round in 0..25_u64 {
        let mut child = Command::new(&program)
            .args(["--exact", "git::tests::kills::work_until_killed"])
            .env(ROOT, &world.root)
            .env(ADDRESS, world.repo.address.as_str())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("start");
        tokio::time::sleep(Duration::from_millis(40 + 47 * round)).await;
        assert!(child.try_wait().expect("look").is_none(), "should run");
        // This one can't be caught.
        child.kill().expect("kill");
        child.wait().expect("wait");
        // A commit that had begun is finished without it.
        tokio::time::sleep(Duration::from_millis(150)).await;

        world.link().await;
        let adopted = world.folders.adopt(BRANCH).await;
        let folder = match adopted {
            Ok(created) => created.folder,
            Err(GitError::NoCommit(_)) => world.create().await,
            Err(error) => panic!("round {round}: {error}"),
        };
        let state = world.folders.state(&folder, None).await.expect("state");
        let is_clean = (state.changed, state.untracked) == (0, 0);
        assert!(is_clean, "round {round}: {state:?}");
        world.folders.import(&folder).await.expect("import");
        push(&world, &folder).await;
        for trashed in world.folders.trash().await.expect("trash") {
            assert!(trashed.path.join("total.rs").exists(), "round {round}");
        }
        world.remove(&folder).await.expect("remove");
        world
            .folders
            .clean_up(Timestamp::now())
            .await
            .expect("clean up");
    }

    // Git may have worked on for a moment after the last kill.
    tokio::time::sleep(Duration::from_secs(1)).await;
    world.start_again().await;
    let starts = fs::read_dir(world.path("data/git/scratch")).expect("list");
    let folders = starts.filter(|entry| entry.as_ref().expect("entry").path().is_dir());
    assert_eq!(folders.count(), 1, "only the one in use");
}
