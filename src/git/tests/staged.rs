//! What an agent has only staged.

use std::fs;
use std::path::Path;

use jiff::Timestamp;

use super::remove::kept;
use super::world::{World, has_sandbox};
use crate::git::{AgentGit, Agreed, Commit, Kept, StagedFile, WorkFolder};

/// The agent stages a version of each file, then puts the files back.
fn stage(world: &World, agent: &AgentGit, files: &[&str]) {
    for file in files {
        let path = agent.folder.join(file);
        let old = fs::read(&path).ok();
        fs::write(&path, format!("staged {file}")).expect("write");
        world.agent_git(agent, &["add", "--", file]);
        match old {
            Some(old) => fs::write(&path, old).expect("write"),
            None => fs::remove_file(&path).expect("delete"),
        }
    }
}

fn paths(files: &[StagedFile]) -> Vec<&Path> {
    files.iter().map(|file| file.path.as_path()).collect()
}

async fn pushed_with_agent(world: &World) -> (WorkFolder, AgentGit) {
    let folder = world.pushed().await;
    let agent = world.prepare(&folder).await;
    (folder, agent)
}

#[tokio::test]
async fn the_next_agent_is_told() {
    let world = World::new().await;
    if !has_sandbox(&world.git) {
        return;
    }
    let (folder, agent) = pushed_with_agent(&world).await;
    let odd = "a new\nfile";
    stage(&world, &agent, &["total.rs", odd]);
    // Nothing of these is lost.
    fs::write(folder.path().join("there.rs"), "staged and there").expect("write");
    fs::write(folder.path().join("empty.rs"), "").expect("write");
    fs::write(folder.path().join("known.rs"), "one\n").expect("write");
    world.agent_git(&agent, &["add", "there.rs", "empty.rs", "known.rs"]);
    fs::write(folder.path().join("known.rs"), "changed").expect("write");

    let next = world.prepare(&folder).await;

    let left = &next.left_behind;
    assert_eq!(left.commits, []);
    assert_eq!(paths(&left.staged), [odd, "total.rs"].map(Path::new));
    // It is kept as if it had commits.
    let old = world.folders.old_agents().await.expect("list").remove(0);
    let aged = old.path.with_file_name("1000~feat~old");
    fs::rename(&old.path, &aged).expect("rename");
    world
        .folders
        .clean_up(Timestamp::now())
        .await
        .expect("clean up");
    assert!(aged.exists());
    let words = ["cat-file", "-p", left.staged[1].id.as_str()];
    assert_eq!(world.git_in(&aged, &words), "staged total.rs");
}

#[tokio::test]
async fn a_work_folder_goes_only_with_a_word_of_the_user() {
    let world = World::new().await;
    if !has_sandbox(&world.git) {
        return;
    }
    let (folder, agent) = pushed_with_agent(&world).await;
    stage(&world, &agent, &["total.rs"]);

    let Kept::Forgotten(forgotten) = kept(&world, &folder).await else {
        panic!("should name it");
    };

    assert_eq!(paths(&forgotten.agent.staged), [Path::new("total.rs")]);
    let agreed = Agreed {
        forgotten: forgotten.ids().cloned().collect::<Vec<Commit>>(),
        ..Agreed::default()
    };
    assert!(world.folders.remove(&folder, &agreed, None).await.is_ok());
}

/// An index can name any path.
#[tokio::test]
async fn paths_that_git_does_not_take_are_named_as_well() {
    let world = World::new().await;
    if !has_sandbox(&world.git) {
        return;
    }
    let (folder, agent) = pushed_with_agent(&world).await;
    stage(&world, &agent, &["xgit-config"]);
    let script = "sed -i 's/xgit-config/.git\\/config/' .git/index";
    assert!(world.agent_runs(&agent, script));

    let next = world.folders.prepare_agent(&folder).await;

    // Git may also refuse to read such an index at all.
    if let Ok(next) = next {
        let staged = paths(&next.left_behind.staged);
        assert_eq!(staged, [Path::new(".git/config")]);
    }
}
