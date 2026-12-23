//! Commits of an agent that are too big.

use std::fs::{self, File};

use super::world::{BRANCH, World, has_sandbox};
use crate::git::sizes::{Limits, check_sizes};
use crate::git::stand_in::StandIn;
use crate::git::{GitError, TooBig};

#[tokio::test]
async fn a_very_big_file_is_not_imported() {
    let world = World::new().await;
    if !has_sandbox(&world.git) {
        return;
    }
    let folder = world.create().await;
    let agent = world.prepare(&folder).await;
    let file = File::create(folder.path().join("a video.mp4")).expect("create");
    file.set_len(101 * 1024 * 1024).expect("size");
    world.agent_git(&agent, &["add", "."]);
    world.agent_git(&agent, &["commit", "--quiet", "-m", "big"]);
    let before = world.commit_of(folder.path(), BRANCH);

    let imported = world.folders.import(&folder).await;

    let big = TooBig::File("a video.mp4".into());
    assert_eq!(imported, Err(GitError::TooBig(big)));
    assert_eq!(world.commit_of(folder.path(), BRANCH), before);
    assert_eq!(world.leftovers(), 0);
}

#[tokio::test]
async fn every_limit_counts() {
    let world = World::new().await;
    if !has_sandbox(&world.git) {
        return;
    }
    let folder = world.create().await;
    let agent = world.prepare(&folder).await;
    let tip = world.agent_work(&agent, "a-file-with-a-long-name.rs");
    fs::write(folder.path().join("unused"), "x".repeat(5000)).expect("write");
    world.agent_git(&agent, &["hash-object", "-w", "unused"]);
    let stand_in = StandIn::of_agent(world.folders.store(), &agent.git).await;
    let stand_in = stand_in.expect("stand-in");
    let base = world.commit_of("remote", "main");
    let wanted = format!("{tip}\n^{base}\n");
    let check = async |file, other, together| {
        let limits = Limits {
            file,
            other,
            together,
            ..Limits::default()
        };
        check_sizes(&stand_in, &wanted, limits).await
    };

    assert_eq!(
        check(1000, 1000, 2000).await,
        Ok(()),
        "without the unused one"
    );
    let small = check(5, 1000, 2000).await;
    let file = TooBig::File("a-file-with-a-long-name.rs".into());
    assert_eq!(small, Err(GitError::TooBig(file)));
    let small = check(1000, 50, 2000).await;
    assert!(matches!(small, Err(GitError::TooBig(TooBig::Other(_)))));
    let small = check(1000, 1000, 100).await;
    assert_eq!(small, Err(GitError::TooBig(TooBig::Together)));
}

/// Its Git folder can name other places with objects.
#[tokio::test]
async fn objects_can_not_be_hidden_from_the_check() {
    let world = World::new().await;
    if !has_sandbox(&world.git) {
        return;
    }
    let folder = world.create().await;
    let agent = world.prepare(&folder).await;
    world.agent_work(&agent, "round.rs");
    let script = "cd .git && mv objects elsewhere && mkdir -p objects/info objects/pack \
        && echo ../elsewhere > objects/info/alternates";
    assert!(world.agent_runs(&agent, script));
    let before = world.commit_of(folder.path(), BRANCH);

    let imported = world.folders.import(&folder).await;

    assert!(!matches!(
        imported,
        Ok(crate::git::Imported::Commits { .. })
    ));
    assert_eq!(world.commit_of(folder.path(), BRANCH), before);
}
