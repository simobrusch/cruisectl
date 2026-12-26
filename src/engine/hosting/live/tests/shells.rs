//! Shells of the user near the work folders of agents.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use uuid::Uuid;

use super::stage::*;
use crate::domain::Shell;
use crate::terminal::Colors;

const BESIDE: &str = "An agent works in this folder.";

/// What Git in a shell that starts there is told.
async fn shell_in(stage: &Stage, folder: &Path) -> bool {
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
    stage
        .until(|now| {
            let mut shells = now.shells.iter();
            shells.any(|x| x.id == id && x.state.is_over())
        })
        .await;
    let seen = fs::read_to_string(folder.join("seen")).expect("should tell");
    assert!(seen.contains("PATH="), "{seen}");
    seen.contains("core.fsmonitor")
}

/// No session tells of an agent there: only the last ones are kept.
#[tokio::test]
async fn a_shell_in_an_old_agents_folder_is_still_careful() {
    let stage = Stage::new().await;
    let work = stage.dir.path().join("work");
    let around = stage.dir.path().join("around");

    assert!(!shell_in(&stage, stage.dir.path()).await, "none was made");
    assert!(shell_in(&stage, &work.join("shop/pay/feat")).await);
    assert!(shell_in(&stage, &work).await);
    assert!(shell_in(&stage, stage.dir.path()).await, "it is around it");
    assert!(!shell_in(&stage, &around).await);
}

/// Whoever opened a shell first wants to know it as well.
#[tokio::test]
async fn the_warning_is_there_exactly_as_long_as_the_agent() {
    let stage = Stage::new().await;
    let folder = stage.fake.folder.clone();
    let open = async |folder: &Path| {
        fs::create_dir_all(folder).expect("folder");
        let env = vec![("SHELL".into(), "/bin/sh".into())];
        let colors = Colors::default();
        let shell = stage
            .engine
            .start_shell_with(env, folder.into(), SIZE, colors);
        shell.await.expect("starts")
    };
    let is_warned = |id: Uuid| {
        let now = stage.snapshot();
        let shell = now.shells.iter().find(|x| x.id == id).expect("a shell");
        shell.notes.iter().any(|note| note.starts_with(BESIDE))
    };
    let early = open(&folder).await;
    assert!(!is_warned(early));

    let session = stage.start().await;
    let late = open(&folder.join("src")).await;
    let other = open(&stage.dir.path().join("api")).await;
    assert!(is_warned(early) && is_warned(late) && !is_warned(other));

    // Nothing can be done in it any more.
    stage.engine.terminals().stop(late).expect("runs");
    let is_over = |x: &Shell| x.id == late && x.state.is_over();
    stage.until(|now| now.shells.iter().any(is_over)).await;
    assert!(is_warned(early) && !is_warned(late));

    stage.engine.terminals().stop(session).expect("runs");
    stage.until_put_away(session).await;
    assert!(!is_warned(early) && !is_warned(late));
}

#[tokio::test]
async fn a_place_of_work_folders_that_can_not_be_read_counts_as_full() {
    let stage = Stage::new().await;
    fs::write(stage.dir.path().join("work"), "no folder").expect("write");
    assert!(shell_in(&stage, stage.dir.path()).await);
}
