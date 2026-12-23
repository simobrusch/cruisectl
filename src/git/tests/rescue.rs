//! The work folder is gone, but an agent has commits.

use std::fs;
use std::path::Path;

use super::world::{BRANCH, World, has_sandbox};
use crate::git::{Commit, GitError, Imported, Kept};

/// The commits that the agent has made on the branch and on another one.
async fn abandoned(world: &World) -> [Commit; 2] {
    let folder = world.create().await;
    let agent = world.prepare(&folder).await;
    let first = world.agent_work(&agent, "round.rs");
    world.agent_git(&agent, &["checkout", "--quiet", "-b", "side", "HEAD~1"]);
    let second = world.agent_work(&agent, "side.rs");
    fs::create_dir_all(agent.git.join("modules/lib")).expect("folder");
    fs::write(folder.path().join("staged.rs"), "staged").expect("write");
    world.agent_git(&agent, &["add", "staged.rs"]);
    fs::remove_dir_all(folder.path()).expect("delete");
    [first, second]
}

#[tokio::test]
async fn commits_of_an_agent_without_a_work_folder_can_be_kept() {
    let world = World::new().await;
    if !has_sandbox(&world.git) {
        return;
    }
    let commits = abandoned(&world).await;
    let base = world.commit_of("remote", "main");
    let created = world.folders.create(BRANCH, &base).await;
    assert_eq!(created, Err(GitError::AgentWork));
    world.git_in("remote", &["branch", BRANCH, "main"]);
    world.folders.store().fetch().await.expect("fetch");
    let adopted = world.folders.adopt(BRANCH).await;
    assert_eq!(adopted, Err(GitError::AgentWork));

    let rescued = world.folders.rescue(BRANCH, &base).await.expect("rescue");

    let folder = rescued.created.folder;
    assert_eq!(world.commit_of(folder.path(), "HEAD"), base);
    assert_eq!(rescued.commits.len(), 2);
    for commit in &commits {
        assert!(rescued.commits.iter().any(|kept| kept.id == *commit));
        let name = format!("refs/agent/kept/{commit}");
        assert_eq!(&world.commit_of(folder.path(), &name), commit);
    }
    assert_eq!(rescued.repos, [Path::new("modules/lib")]);
    let staged: Vec<_> = rescued.staged.iter().map(|file| &file.path).collect();
    assert_eq!(staged, [Path::new("staged.rs")]);
    world.git_in(folder.path(), &["fsck", "--strict"]);
    assert_eq!(world.git_in(folder.path(), &["status", "--porcelain"]), "");
    assert_eq!(world.leftovers(), 0);
}

#[tokio::test]
async fn the_folder_of_an_agent_can_be_put_aside_and_back() {
    let world = World::new().await;
    if !has_sandbox(&world.git) {
        return;
    }
    let [first, _] = abandoned(&world).await;
    world.folders.put_agent_aside(BRANCH).await.expect("aside");
    let folder = world.create().await;
    let old = world.folders.old_agents().await.expect("list");
    assert_eq!(old.len(), 1);
    assert_eq!(old[0].branch, BRANCH);

    world.folders.restore_agent(&old[0]).await.expect("restore");

    assert_eq!(world.folders.old_agents().await, Ok(vec![]));
    fs::write(folder.path().join("round.rs"), "round.rs").expect("write");
    let imported = world.folders.import(&folder).await;
    assert!(matches!(imported, Ok(Imported::Commits { to, .. }) if to == first));
    let again = world.folders.restore_agent(&old[0]).await;
    assert_eq!(again, Err(GitError::Missing(old[0].path.clone())));
}

#[tokio::test]
async fn an_old_folder_of_an_agent_goes_with_a_word_of_the_user() {
    let world = World::new().await;
    if !has_sandbox(&world.git) {
        return;
    }
    let commits = abandoned(&world).await;
    world.folders.put_agent_aside(BRANCH).await.expect("aside");
    let old = world.folders.old_agents().await.expect("list").remove(0);
    let delete = async |agreed: &[Commit]| world.folders.delete_old_agent(&old, agreed).await;
    let modules = old.path.join("modules");
    let repos = Kept::Repos(vec![modules.join("lib")]);
    assert_eq!(delete(&commits).await, Err(repos));
    fs::remove_dir_all(modules).expect("delete");

    let Err(Kept::Forgotten(forgotten)) = delete(&commits).await else {
        panic!("one more is only staged");
    };

    let ids: Vec<Commit> = forgotten.ids().cloned().collect();
    assert_eq!((ids.len(), forgotten.agent.staged.len()), (3, 1));
    assert!(old.path.exists());
    assert_eq!(delete(&ids).await, Ok(()));
    assert!(!old.path.exists());
    assert_eq!(world.leftovers(), 0);
    let missing = GitError::Missing(old.path.clone());
    assert_eq!(delete(&ids).await, Err(Kept::Unknown(missing)));
}
