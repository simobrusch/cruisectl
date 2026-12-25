//! Shells of the user near the work folders of agents.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use super::stage::*;
use crate::terminal::Colors;

const BESIDE: &str = "An agent works in this folder.";

/// What Git in a shell that starts there is told, and what the user hears about it.
async fn shell_in(stage: &Stage, folder: &Path) -> (bool, Vec<String>) {
    fs::create_dir_all(folder).expect("folder");
    let shell = stage.dir.path().join("shell");
    fs::write(&shell, "#!/bin/sh\nenv > seen\n").expect("write");
    fs::set_permissions(&shell, fs::Permissions::from_mode(0o755)).expect("chmod");
    let env = vec![
        ("SHELL".into(), shell.display().to_string()),
        ("PATH".into(), "/usr/bin:/bin".into()),
    ];
    let started = stage
        .engine
        .start_shell_with(env, folder.into(), SIZE, Colors::default());
    let id = started.await.expect("starts");
    let now = stage
        .until(|now| {
            let mut shells = now.shells.iter();
            shells.any(|x| x.id == id && x.state.is_over())
        })
        .await;
    let seen = fs::read_to_string(folder.join("seen")).expect("should tell");
    assert!(seen.contains("PATH="), "{seen}");
    let shell = now.shells.iter().find(|x| x.id == id).expect("a shell");
    (seen.contains("core.fsmonitor"), shell.notes.clone())
}

/// Only the last sessions are kept, but what an agent left in a folder stays.
#[tokio::test]
async fn a_shell_in_an_old_agents_folder_is_still_careful() {
    let stage = Stage::new().await;
    let work = stage.dir.path().join("work");
    let around = stage.dir.path().join("around");
    assert!(stage.snapshot().sessions.is_empty());

    assert!(!shell_in(&stage, stage.dir.path()).await.0, "none was made");
    assert!(shell_in(&stage, &work.join("shop/pay/feat")).await.0);
    assert!(shell_in(&stage, &work).await.0);
    assert!(
        shell_in(&stage, stage.dir.path()).await.0,
        "it is around it"
    );
    assert!(!shell_in(&stage, &around).await.0);
}

#[tokio::test]
async fn a_shell_beside_an_agent_at_work_says_so() {
    let stage = Stage::new().await;
    let session = stage.start().await;
    let folder = stage.fake.folder.clone();
    let below = folder.join("src");

    for folder in [&folder, &below] {
        let (is_careful, notes) = shell_in(&stage, folder).await;
        assert!(is_careful);
        assert!(
            notes.iter().any(|note| note.starts_with(BESIDE)),
            "{notes:?}"
        );
    }
    let (_, notes) = shell_in(&stage, &stage.dir.path().join("api")).await;
    assert_eq!(notes, Vec::<String>::new());

    stage.engine.terminals().stop(session).expect("runs");
    stage.until_put_away(session).await;
    let (is_careful, notes) = shell_in(&stage, &folder).await;
    assert!(is_careful);
    assert_eq!(notes, Vec::<String>::new(), "nobody is at work there");
}
