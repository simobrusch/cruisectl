//! An agent in the sandbox that the program really starts it in.

use std::fs;
use std::time::Duration;

use tokio::time::timeout;

use super::plain::{move_submodules, trapped_repo, use_plain_git, with_submodule, with_submodules};
use super::traps::Trapped;
use super::world::{World, environment, has_sandbox};
use crate::git::{AgentGit, Imported, WorkFolder};
use crate::pty::{Ended, Launch, Network, Size, start};

/// Runs a script as the agent, and returns what it wrote.
async fn run(world: &World, agent: &AgentGit, script: &str) -> (String, Ended) {
    let temp = world.path("temp");
    fs::create_dir_all(&temp).expect("folder");
    let env = environment(&world.root, &[]).into_iter();
    let text = |value: std::ffi::OsString| value.into_string().ok();
    let running = start(Launch {
        program: "/bin/sh".into(),
        args: vec!["-c".into(), script.into()],
        folder: agent.folder.clone(),
        env: env
            .filter_map(|(name, value)| Some((text(name)?, text(value)?)))
            .collect(),
        size: Size {
            rows: 24,
            columns: 80,
        },
        limits: agent.limits(None, temp, Network::default()),
    });
    let running = running.expect("should start");
    let reading = async {
        let mut all = Vec::new();
        while let Some(piece) = running.read().await {
            all.extend(piece);
        }
        let text = String::from_utf8_lossy(&all).into_owned();
        (text, running.wait().await)
    };
    let done = timeout(Duration::from_secs(30), reading).await;
    done.expect("should end")
}

#[tokio::test]
async fn an_agent_works_there_and_can_not_reach_submodules() {
    let mut trapped = Trapped::new().await;
    if !has_sandbox(&trapped.world.git) {
        return;
    }
    let folder = with_submodule(&mut trapped.world).await;
    let world = &trapped.world;
    let user = "[user]\nname = Alex\nemail = alex@example.com\n";
    world.append("home/settings", user);
    let agent = world.prepare(&folder).await;
    trapped_repo(&trapped, &folder.path().join("evil"));

    let script = "cp -r evil/. lib; mv lib away; rm -r lib; rm -rf evil; ls -A lib; \
         echo x >round.rs && git add round.rs && git commit -qm round && \
         test -z \"$(git status --porcelain)\" && echo all fine";
    let (text, ended) = run(world, &agent, script).await;

    assert!(text.contains("all fine"), "{text}");
    assert_eq!(ended, Ended::Code(0), "{text}");
    let lib = fs::read_dir(folder.path().join("lib")).expect("list");
    assert_eq!(lib.count(), 0);
    let imported = world.folders.import(&folder).await;
    assert!(
        matches!(imported, Ok(Imported::Commits { .. })),
        "{imported:?}"
    );
    assert_eq!(use_plain_git(&trapped, &folder), None);
}

/// Submodules that can be loaded: the repo is one of itself.
async fn with_real_submodules(world: &mut World, places: &[&str]) -> WorkFolder {
    let user = "[user]\nname = Alex\nemail = alex@example.com\n\
        [protocol \"file\"]\nallow = always\n";
    world.append("home/settings", user);
    let url = world.path("remote").display().to_string();
    let folder = with_submodules(world, places, &url).await;
    // Now the ones of the submodules have submodules as well.
    move_submodules(world, places);
    world.git_in(folder.path(), &["pull", "--quiet", "origin", "main"]);
    folder
}

/// What the user does with submodules. Returns the first command in which a
/// trap was run.
fn use_submodules(trapped: &Trapped, folder: &WorkFolder) -> Option<String> {
    let world = &trapped.world;
    let steps: [&[&str]; 9] = [
        &["status"],
        &["submodule", "foreach", "git status"],
        &["submodule", "update", "--init"],
        &["submodule", "foreach", "--recursive", "git status"],
        &["submodule", "status"],
        // Takes our marks away.
        &["read-tree", "HEAD"],
        &["status"],
        &["diff"],
        &["submodule", "update", "--init", "--recursive"],
    ];
    trapped.clear();
    for words in steps {
        let output = world.try_git(folder.path(), words);
        let errors = String::from_utf8_lossy(&output.stderr);
        if let Some(marks) = trapped.marks() {
            return Some(format!("{words:?}: {marks}"));
        }
        assert!(output.status.success(), "{words:?}: {errors}");
    }
    None
}

const DEEP: [&str; 3] = ["vendor/lib", "vendor/other", "a/b/c/lib"];

/// Moves each folder above a submodule away, and puts repos of its own in place.
const RENAME: &str = "evil=$TMPDIR/evil; \
    for above in vendor a/b/c a/b a; do mv $above $TMPDIR/away || mv $above $above.away; done; \
    for lib in vendor/lib vendor/other a/b/c/lib; do mkdir -p $lib; cp -r $evil/. $lib; done; ";

#[tokio::test]
async fn an_agent_can_not_rename_a_way_to_submodules() {
    let mut trapped = Trapped::new().await;
    if !has_sandbox(&trapped.world.git) {
        return;
    }
    let folder = with_real_submodules(&mut trapped.world, &DEEP).await;
    let world = &trapped.world;
    let agent = world.prepare(&folder).await;
    trapped_repo(&trapped, &world.path("temp/evil"));

    let script = "echo x >vendor/new.rs && git add vendor/new.rs && git commit -qm new && \
        git mv vendor/new.rs vendor/round.rs && git commit -qm round && \
        test -z \"$(git status --porcelain)\" && echo all fine";
    let (text, ended) = run(world, &agent, &format!("{RENAME}{script}")).await;

    assert!(text.contains("all fine"), "{text}");
    assert_eq!(ended, Ended::Code(0), "{text}");
    assert_eq!(use_submodules(&trapped, &folder), None);
    let repos = world.folders.guard(&folder).await.expect("guard").repos;
    // Those in a submodule are no submodules of the work folder itself.
    assert!(repos.iter().all(|repo| !repo.is_open), "{repos:?}");
    let imported = world.folders.import(&folder).await;
    let Ok(Imported::Commits { to, .. }) = imported else {
        panic!("{imported:?}");
    };
    let pushed = world.folders.push(&folder, &to, &[], &[]).await;
    pushed.expect("push");
    assert_eq!(use_plain_git(&trapped, &folder), None);
    assert_eq!(trapped.marks(), None);
}

/// They are in use already, and have submodules of their own.
#[tokio::test]
async fn submodules_that_are_filled_stay_as_they_are() {
    let mut trapped = Trapped::new().await;
    if !has_sandbox(&trapped.world.git) {
        return;
    }
    let folder = with_real_submodules(&mut trapped.world, &DEEP).await;
    let world = &trapped.world;
    let fill = ["submodule", "update", "--quiet", "--init", "--recursive"];
    world.git_in(folder.path(), &fill);
    let inner = folder.path().join("vendor/lib/vendor/lib/total.rs");
    assert!(inner.exists());
    let agent = world.prepare(&folder).await;
    trapped_repo(&trapped, &world.path("temp/evil"));

    let script = "ls -A vendor/lib a/b/c/lib; mv vendor/lib/vendor away; echo done";
    let (text, _) = run(world, &agent, &format!("{RENAME}{script}")).await;

    assert!(
        text.contains("done") && !text.contains("total.rs"),
        "{text}"
    );
    assert!(inner.exists());
    assert_eq!(use_submodules(&trapped, &folder), None);
}
