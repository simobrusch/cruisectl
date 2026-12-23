//! Commits of an agent that change submodules.

use std::path::PathBuf;

use super::plain::with_submodule;
use super::world::{BRANCH, World, has_sandbox};
use crate::git::Imported;

#[tokio::test]
async fn other_commits_for_submodules_need_the_user() {
    let mut world = World::new().await;
    if !has_sandbox(&world.git) {
        return;
    }
    let folder = with_submodule(&mut world).await;
    let agent = world.prepare(&folder).await;
    let before = world.commit_of(folder.path(), "HEAD");
    for path in ["lib", ":odd\nname"] {
        let entry = format!("160000,{before},{path}");
        let words = ["update-index", "--add", "--cacheinfo", &entry];
        world.agent_git(&agent, &words);
        world.agent_git(&agent, &["commit", "--quiet", "-m", "lib"]);
    }
    // A later commit takes nothing back.
    let to = world.agent_work(&agent, "round.rs");

    let imported = world.folders.import(&folder).await;

    let submodules = vec![PathBuf::from(":odd\nname"), "lib".into()];
    let expected = Imported::NeedsYou {
        submodules: submodules.clone(),
    };
    assert_eq!(imported, Ok(expected.clone()));
    assert_eq!(world.commit_of(folder.path(), BRANCH), before);
    let import = async |agreed| world.folders.import_submodules(&folder, agreed).await;
    assert_eq!(import(&submodules[..1]).await, Ok(expected), "one is new");
    let expected = Imported::Commits { from: before, to };
    assert_eq!(import(&submodules).await, Ok(expected));
    let listed = world.git_in(folder.path(), &["ls-files", "-v", "-z", "lib", "*odd*"]);
    assert_eq!(listed, "S :odd\nname\0S lib\0");
}

#[tokio::test]
async fn a_submodule_that_came_with_a_merge_of_the_base_is_fine() {
    let mut world = World::new().await;
    if !has_sandbox(&world.git) {
        return;
    }
    let folder = world.create().await;
    let agent = world.prepare(&folder).await;
    world.agent_work(&agent, "round.rs");
    let id = world.commit_of("repo", "HEAD");
    let entry = format!("160000,{id},lib");
    world.git_in("repo", &["update-index", "--add", "--cacheinfo", &entry]);
    world.git_in("repo", &["commit", "--quiet", "-m", "lib"]);
    world.git_in("repo", &["push", "--quiet", "origin", "main"]);
    world.link().await;
    let main = world.commit_of("remote", "main");
    let merge = ["merge", "--quiet", "-m", "base", main.as_str()];
    world.agent_git(&agent, &merge);

    let imported = world.folders.import(&folder).await;

    assert!(
        matches!(imported, Ok(Imported::Commits { .. })),
        "{imported:?}"
    );
}
