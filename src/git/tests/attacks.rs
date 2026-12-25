//! An agent changes its Git folder so that the import runs something, or takes
//! commits from elsewhere. A real sandbox has to be there for these.

use std::fs;
use std::os::unix::fs::symlink;
use std::path::Path;

use jiff::Timestamp;

use super::traps::{HOOKS, SETTINGS, Trapped};
use super::world::{BRANCH, World, has_sandbox};
use crate::git::inside::{Bubblewrap, Inside, View};
use crate::git::stand_in::StandIn;
use crate::git::walk::delete;
use crate::git::{AgentGit, Commit, Imported, WorkFolder};

/// A repo of the user that nobody linked.
fn private_repo(world: &World) -> Commit {
    world.git_in("", &["init", "--quiet", "--initial-branch=main", "private"]);
    world.write("private/secret", "secret\n");
    world.git_in("private", &["add", "."]);
    world.git_in("private", &["commit", "--quiet", "-m", "private"]);
    world.git_in("private", &["repack", "-a", "-d", "-q"]);
    world.commit_of("private", "main")
}

fn replace_with_link(target: &Path, place: &Path) {
    let _ = fs::remove_dir_all(place);
    let _ = fs::remove_file(place);
    fs::create_dir_all(place.parent().expect("folder")).expect("folder");
    symlink(target, place).expect("link");
}

/// The import gave an error or nothing, and the work folder has no such commit.
async fn assert_not_imported(world: &World, folder: &WorkFolder, stolen: &Commit, name: &str) {
    let imported = world.folders.import(folder).await;
    let has_failed = matches!(imported, Err(_) | Ok(Imported::Nothing));
    assert!(has_failed, "{name}: {imported:?}");
    let there = ["cat-file", "-e", stolen.as_str()];
    let there = world.try_git(folder.path(), &there).status.success();
    assert!(!there, "{name}");
}

#[tokio::test]
async fn no_setting_of_the_agent_runs_a_program() {
    let trapped = Trapped::new().await;
    let world = &trapped.world;
    if !has_sandbox(&world.git) {
        return;
    }
    let folder = world.create().await;
    fs::write(
        folder.path().join(".gitattributes"),
        "* diff=evil merge=evil\n",
    )
    .expect("write");
    for (number, setting) in SETTINGS.iter().enumerate() {
        let agent = world.prepare(&folder).await;
        if number == 0 {
            world.agent_git(&agent, &["add", "."]);
        }
        let commit = world.agent_work(&agent, &format!("{number}.rs"));
        set_traps(&trapped, &agent, setting);

        let imported = world.folders.import(&folder).await.expect(setting);

        assert!(matches!(imported, Imported::Commits { to, .. } if to == commit));
        world.git_in(folder.path(), &["status"]);
        world.git_in(folder.path(), &["diff", "HEAD~1"]);
        assert_eq!(world.push(&folder).await, Ok(commit), "{setting}");
        trapped.assert_untouched(setting);
    }
    world.remove(&folder).await.expect("remove");
    trapped.assert_untouched("remove");
}

fn set_traps(trapped: &Trapped, agent: &AgentGit, setting: &str) {
    let config = agent.git.join("config");
    let old = fs::read_to_string(&config).expect("read");
    let trap = trapped.filled("[core]\nfsmonitor = {trap}\nhooksPath = {hooks}");
    // Git stops if it reads the last one.
    let more = trapped.filled(setting) + "\n[core]\nrepositoryformatversion = 99\n";
    fs::write(&config, old + &more).expect("write");
    fs::write(agent.git.join("config.worktree"), trap).expect("write");
    fs::create_dir_all(agent.git.join("hooks")).expect("folder");
    for hook in HOOKS {
        let place = agent.git.join("hooks").join(hook);
        fs::copy(&trapped.trap, place).expect("copy");
    }
    fs::create_dir_all(agent.git.join("info")).expect("folder");
    let attributes = "* filter=evil diff=evil\n";
    fs::write(agent.git.join("info/attributes"), attributes).expect("write");
}

#[tokio::test]
async fn a_link_to_another_repo_brings_nothing_of_it() {
    let world = World::new().await;
    if !has_sandbox(&world.git) {
        return;
    }
    let folder = world.create().await;
    let agent = world.prepare(&folder).await;
    let stolen = private_repo(&world);
    let private = world.path("private/.git");
    let branch = format!("refs/heads/{BRANCH}");
    replace_with_link(&private.join("refs/heads/main"), &agent.git.join(&branch));
    replace_with_link(
        &private.join("objects/pack"),
        &agent.git.join("objects/pack"),
    );
    // Outside of the sandbox, it has that commit now.
    world.git_in(&agent.git, &["cat-file", "-e", &format!("{BRANCH}:secret")]);

    assert_not_imported(&world, &folder, &stolen, "links").await;
}

/// The name of a private commit is known, but not what is in it.
#[tokio::test]
async fn a_branch_without_its_objects_brings_nothing() {
    let world = World::new().await;
    if !has_sandbox(&world.git) {
        return;
    }
    let folder = world.create().await;
    let stolen = private_repo(&world);
    for place in ["nowhere", "objects/pack", "objects/info/alternates"] {
        world.folders.put_agent_aside(BRANCH).await.expect("aside");
        let data = world.prepare(&folder).await.git;
        let branch = data.join("refs/heads").join(BRANCH);
        fs::create_dir_all(branch.parent().expect("folder")).expect("folder");
        fs::write(&branch, format!("{stolen}\n")).expect("write");
        let private = world.path("private/.git/objects");
        match place {
            "objects/pack" => replace_with_link(&private.join("pack"), &data.join(place)),
            "objects/info/alternates" => {
                let old = fs::read_to_string(data.join(place)).expect("read");
                let lines = format!("{old}{}\n", private.display());
                fs::write(data.join(place), lines).expect("write");
            }
            _ => {}
        }

        assert_not_imported(&world, &folder, &stolen, place).await;
    }
}

#[tokio::test]
async fn links_in_place_of_whole_folders_bring_nothing() {
    let world = World::new().await;
    if !has_sandbox(&world.git) {
        return;
    }
    let stolen = private_repo(&world);
    for (number, name) in ["refs", "objects", "HEAD", "packed-refs"]
        .iter()
        .enumerate()
    {
        let branch = format!("feat/PAY-{number}");
        let folder = world.create_for(&branch).await;
        world.push(&folder).await.expect("push");
        let agent = world.prepare(&folder).await;
        world.git_in("private", &["branch", "--force", &branch, "main"]);
        world.git_in("private", &["pack-refs", "--all"]);
        let private = world.path("private/.git").join(name);
        replace_with_link(&private, &agent.git.join(name));

        assert_not_imported(&world, &folder, &stolen, name).await;
        // It never gets to the user's repo, wherever it goes itself.
        let _ = world.folders.prepare_agent(&folder).await;
        let _ = world.remove(&folder).await;
        assert_eq!(world.commit_of("private", "main"), stolen, "{name}");
        world.git_in("private", &["fsck"]);
    }
}

#[tokio::test]
async fn links_to_files_of_the_user_change_nothing_there() {
    let world = World::new().await;
    if !has_sandbox(&world.git) {
        return;
    }
    let folder = world.pushed().await;
    let agent = world.prepare(&folder).await;
    world.agent_work(&agent, "more.rs");
    world.write("home/.bashrc", "alias x=y\n");
    world.write("home/keep/notes", "mine\n");
    let home = world.path("home");
    for name in ["logs/HEAD", "index", "config", "refs/agent/head"] {
        replace_with_link(&home.join(".bashrc"), &agent.git.join(name));
    }
    for name in ["hooks", "worktrees", "modules", "info", "refs/keep"] {
        replace_with_link(&home.join("keep"), &agent.git.join(name));
    }

    let _ = world.folders.import(&folder).await;
    assert!(world.folders.prepare_agent(&folder).await.is_err());
    assert!(world.remove(&folder).await.is_err());
    world.folders.put_agent_aside(BRANCH).await.expect("aside");
    let old = world.path("data/git/old/shop/pay");
    let aside = fs::read_dir(&old).expect("list").next().expect("one");
    let aside = aside.expect("entry").path();
    let aged = old.join("1000~feat~old");
    fs::rename(aside, &aged).expect("rename");
    world
        .folders
        .clean_up(Timestamp::now())
        .await
        .expect("clean up");
    assert!(aged.exists(), "it can have commits that nobody else has");
    delete(&aged).expect("delete");

    assert_eq!(fs::read_dir(&old).expect("list").count(), 0);
    let read = |name: &str| fs::read_to_string(home.join(name)).expect("read");
    assert_eq!(read(".bashrc"), "alias x=y\n");
    assert_eq!(read("keep/notes"), "mine\n");
    assert_eq!(fs::read_dir(home.join("keep")).expect("list").count(), 1);
}

#[tokio::test]
async fn git_in_the_sandbox_sees_only_the_folder_of_the_agent() {
    let world = World::new().await;
    if !has_sandbox(&world.git) {
        return;
    }
    let folder = world.create().await;
    let agent = world.prepare(&folder).await;
    let second = world.create_for("feat/PAY-143").await;
    let second = world.prepare(&second).await;
    let stand_in = StandIn::of_agent(world.folders.store(), &agent.git).await;
    let stand_in = stand_in.expect("stand-in");
    let can_read = async |path: &Path| {
        let call = stand_in.call(["hash-object", "--no-filters"]).path(path);
        stand_in.ask(&call).await.is_ok()
    };

    assert!(can_read(&agent.git.join("config")).await);
    for hidden in [
        world.path("home/settings"),
        second.git.join("config"),
        folder.path().join("total.rs"),
        folder.path().join(".git/config"),
        "/etc/passwd".into(),
    ] {
        assert!(!can_read(&hidden).await, "{}", hidden.display());
        assert!(fs::read(&hidden).is_ok());
    }
    let write = ["update-ref", "refs/heads/x", "HEAD"];
    assert!(stand_in.ask(&stand_in.call(write)).await.is_err());
}

/// An object that says it is another one.
#[tokio::test]
async fn broken_commits_are_not_taken() {
    let world = World::new().await;
    if !has_sandbox(&world.git) {
        return;
    }
    let folder = world.create().await;
    let agent = world.prepare(&folder).await;
    let before = world.commit_of(folder.path(), "HEAD");
    // A path that would lead into the Git folder.
    let blob = world.agent_git(&agent, &["rev-parse", "HEAD:total.rs"]);
    let raw: Vec<u8> = (0..blob.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&blob[at..at + 2], 16).expect("hex"))
        .collect();
    let tree = [&b"100644 .git\0"[..], &raw].concat();
    fs::write(folder.path().join("tree"), tree).expect("write");
    let words = ["hash-object", "-w", "--literally", "-t", "tree", "tree"];
    let tree = world.agent_git(&agent, &words);
    let commit = world.agent_git(&agent, &["commit-tree", "-p", "HEAD", "-m", "x", &tree]);
    let branch = format!("refs/heads/{BRANCH}");
    world.agent_git(&agent, &["update-ref", &branch, &commit]);

    let imported = world.folders.import(&folder).await;

    assert!(imported.is_err(), "{imported:?}");
    assert_eq!(world.commit_of(folder.path(), "HEAD"), before);
}

/// A small file can take all memory to read, and it is the user's computer.
#[tokio::test]
async fn git_in_the_sandbox_gets_only_so_much_memory() {
    let world = World::new().await;
    if !has_sandbox(&world.git) {
        return;
    }
    let sandbox = Bubblewrap::find(Vec::new()).expect("bwrap");
    let view = View {
        folder: "/usr".into(),
        others: Vec::new(),
    };

    let mut command = sandbox.command("/bin/sh".as_ref(), &view);
    let output = command.args(["-c", "ulimit -d"]).output().await;

    let output = output.expect("sandbox").stdout;
    let limit: Result<u64, _> = String::from_utf8_lossy(&output).trim().parse();
    assert!(limit.is_ok_and(|limit| limit <= 4 * 1024 * 1024));
}
