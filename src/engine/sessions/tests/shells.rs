//! The user's own shells.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use super::kept::{World, close, until};
use super::support::SIZE;
use crate::terminal::Colors;

#[tokio::test]
async fn a_shell_starts_in_its_real_folder_and_is_not_in_the_log() {
    let world = World::new();
    let engine = world.engine();
    let link = world.dir.path().join("link");
    let folder = world.dir.path().join("folder");
    fs::create_dir(&folder).expect("create");
    std::os::unix::fs::symlink(&folder, &link).expect("link");

    let env = || {
        let home = world.dir.path().display().to_string();
        vec![("SHELL".into(), "/bin/sh".into()), ("HOME".into(), home)]
    };
    let shell = |folder| engine.start_shell_with(env(), folder, SIZE, Colors::default());
    let started = shell(link).await;
    let id = started.expect("starts");

    let snapshot = (**engine.subscribe().borrow()).clone();
    assert_eq!(snapshot.shells[0].id, id);
    assert_eq!(
        snapshot.shells[0].folder,
        folder.canonicalize().expect("a path")
    );
    assert_eq!(snapshot.running_sessions(), ["shell in folder"]);
    assert!(snapshot.log.is_empty() && snapshot.sessions.is_empty());
    let missing = world.dir.path().join("missing");
    let refused = shell(missing).await;
    assert!(refused.expect_err("no folder").contains("doesn't exist"));
    close(&engine).await;
}

/// Git runs what a repo names as its monitor, and an agent can write one.
#[tokio::test]
async fn a_shell_near_an_agent_is_careful_with_git() {
    let world = World::new();
    let engine = world.engine();
    let folder = |name: &str| {
        let folder = world.dir.path().join(name);
        fs::create_dir(&folder).expect("create");
        folder
    };
    let (of_agent, below, elsewhere) = (folder("agent"), folder("agent/src"), folder("other"));
    let mut agent = world.agent("true");
    agent.launch.folder = of_agent.canonicalize().expect("a path");
    let agent = engine.start_session(agent).await.expect("starts");
    let is_over = |s: &crate::domain::Snapshot| {
        let mut sessions = s.sessions.iter();
        sessions.any(|x| x.id == agent && x.state.is_over())
    };
    until(&engine, is_over).await;
    // Plays the shell and tells what it got.
    let shell = world.dir.path().join("shell");
    fs::write(&shell, "#!/bin/sh\nenv > seen\n").expect("write");
    fs::set_permissions(&shell, fs::Permissions::from_mode(0o755)).expect("chmod");

    let is_careful = async |folder: &Path| {
        let env = vec![
            ("SHELL".into(), shell.display().to_string()),
            ("PATH".into(), "/usr/bin:/bin".into()),
        ];
        let started = engine.start_shell_with(env, folder.into(), SIZE, Colors::default());
        let id = started.await.expect("starts");
        until(&engine, |s| {
            let mut shells = s.shells.iter();
            shells.any(|x| x.id == id && x.state.is_over())
        })
        .await;
        let seen = fs::read_to_string(folder.join("seen")).expect("should tell");
        assert!(seen.contains("PATH="), "{seen}");
        seen.contains("core.fsmonitor")
    };

    assert!(is_careful(&of_agent).await);
    assert!(is_careful(&below).await);
    assert!(!is_careful(&elsewhere).await);
    close(&engine).await;
}
