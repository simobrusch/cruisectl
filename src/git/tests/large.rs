//! Repos with very many files, and commits that take very long.

use std::time::Duration;

use super::world::{World, has_sandbox};
use crate::git::program::Times;
use crate::git::{GitError, Imported};

/// However late it is stopped, the story is as before.
#[tokio::test]
async fn an_import_that_takes_too_long_changes_nothing() {
    let mut world = World::new().await;
    if !has_sandbox(&world.git) {
        return;
    }
    let folder = world.create().await;
    let agent = world.prepare(&folder).await;
    let tip = world.agent_work(&agent, "round.rs");
    let look = |world: &World| {
        let git = |words: &[&str]| world.git_in(folder.path(), words);
        (git(&["rev-parse", "HEAD"]), git(&["ls-files", "--stage"]))
    };
    let before = look(&world);
    let mut stopped = 0;
    for time in (0..).step_by(20).map(Duration::from_millis) {
        let times = Times {
            story: time,
            ..Times::default()
        };
        world.link_with(&[], times).await;

        let imported = world.folders.import(&folder).await;

        if let Ok(imported) = imported {
            assert!(matches!(imported, Imported::Commits { to, .. } if to == tip));
            break;
        }
        let error = GitError::TookTooLong(folder.branch().to_string());
        assert_eq!(imported, Err(error), "{time:?}");
        assert_eq!(look(&world), before, "{time:?}");
        stopped += 1;
    }
    assert!(stopped > 1);
    let state = world.folders.state(&folder, None).await.expect("state");
    assert_eq!((state.changed, state.untracked), (0, 0));
}

#[tokio::test]
async fn a_push_that_takes_too_long_sends_nothing() {
    let mut world = World::new().await;
    let folder = world.create().await;
    world.work(&folder, "round.rs");
    let branch = folder.branch().to_string();
    let mut stopped = 0;
    for time in (0..).step_by(5).map(Duration::from_millis) {
        let times = Times {
            story: time,
            ..Times::default()
        };
        world.link_with(&[], times).await;

        match world.push(&folder).await {
            Ok(_) => break,
            Err(error) => {
                assert_eq!(error, GitError::TookTooLong(branch.clone()), "{time:?}");
                assert!(!world.has_branch("remote", &branch), "{time:?}");
                stopped += 1;
            }
        }
    }
    assert!(stopped > 1, "{stopped}");
    assert!(world.has_branch("remote", &branch));
}

/// Only Git's list of them is so long here, no file is on the disk.
const FILL: &str = r#"
    id=$(git rev-parse HEAD:total.rs)
    long=$(printf "%0200d" 0)
    seq -w 280000 | awk -v start="100644 $id 0" -v long=$long \
        '{ print start "\tx" long "/" $1 }' | git update-index --index-info"#;

#[tokio::test]
async fn a_list_of_files_can_be_very_long() {
    let world = World::new().await;
    let folder = world.create().await;
    let script = world.script("bin/fill", FILL);
    let run = format!("alias.run=!{}", script.display());
    world.git_in(folder.path(), &["-c", &run, "run"]);

    let guarded = world.folders.guard(&folder).await;

    assert_eq!(guarded.expect("guard").repos, []);
}

/// It can fill its own list, and ours has another limit.
#[tokio::test]
async fn too_many_files_of_an_agent_have_the_same_message() {
    let world = World::new().await;
    if !has_sandbox(&world.git) {
        return;
    }
    let folder = world.create().await;
    let agent = world.prepare(&folder).await;
    assert!(world.agent_runs(&agent, FILL));

    let next = world.folders.prepare_agent(&folder).await;

    assert_eq!(next.err(), Some(GitError::TooManyFiles));
}

#[tokio::test]
async fn too_many_files_have_a_message_of_their_own() {
    let mut world = World::new().await;
    let folder = world.create().await;
    let times = Times {
        list: 100,
        ..Times::default()
    };
    world.link_with(&[], times).await;

    let error = world.folders.guard(&folder).await.expect_err("too many");

    assert_eq!(error, GitError::TooManyFiles);
    assert!(
        error
            .to_string()
            .starts_with("This repo has too many files for")
    );
    let error = world.folders.state(&folder, None).await;
    assert_eq!(error, Err(GitError::TooManyFiles));
}
