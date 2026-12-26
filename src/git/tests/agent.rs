//! The Git folder that an agent gets, and what happens to the last one.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::time::Duration;

use jiff::Timestamp;

use super::hidden::HIDDEN;
use super::remove::kept;
use super::story::Story;
use super::world::{BRANCH, World, has_sandbox};
use crate::git::{
    AgentGit, Busy, GitError, Imported, Kept, LostCommit, Operation, Store, WorkFolders,
};

#[tokio::test]
async fn an_agent_starts_where_the_work_folder_is() {
    let world = World::new().await;
    if !has_sandbox(&world.git) {
        return;
    }
    let folder = world.create().await;
    let tip = world.work(&folder, "round.rs");
    fs::write(folder.path().join("staged.rs"), "x").expect("write");
    world.git_in(folder.path(), &["add", "staged.rs"]);
    fs::write(folder.path().join("total.rs"), "changed").expect("write");
    world.append(
        "home/settings",
        r#"[user]
name = "Sam \"S\""
email = s@x.org"#,
    );
    let own = ["config", "user.email", "sam@example.com"];
    world.git_in(folder.path(), &own);
    let header = ["config", "http.extraHeader", "Authorization: secret"];
    world.git_in(folder.path(), &header);

    let agent = world.prepare(&folder).await;

    let AgentGit { git, reads, .. } = &agent;
    assert_eq!(agent.folder, folder.path());
    assert!(!git.starts_with(folder.path()));
    assert_eq!(reads, &[world.path("data/git/stores/shop/pay/objects")]);
    let ask = |words: &[&str]| world.agent_git(&agent, words);
    assert_eq!(ask(&["rev-parse", "HEAD"]), tip.as_str());
    assert_eq!(ask(&["branch", "--show-current"]), BRANCH);
    let expected = "A  staged.rs\n M total.rs";
    assert_eq!(ask(&["status", "--porcelain"]), expected);
    assert_eq!(ask(&["show", ":staged.rs"]), "x");
    assert_eq!(ask(&["config", "user.name"]), "Sam \"S\"");
    assert_eq!(ask(&["config", "--local", "user.email"]), "sam@example.com");
    let refs = ask(&["for-each-ref", "--format=%(refname)"]);
    assert_eq!(refs, format!("refs/heads/{BRANCH}"));
    ask(&["fsck", "--strict"]);
    let config = fs::read_to_string(git.join("config")).expect("read");
    assert!(!config.contains("secret") && !config.contains("remote"));
    assert_eq!(world.leftovers(), 0);
}

#[tokio::test]
async fn the_next_agent_gets_a_new_folder() {
    let world = World::new().await;
    if !has_sandbox(&world.git) {
        return;
    }
    let folder = world.create().await;
    let first = world.prepare(&folder).await;
    let commit = world.agent_work(&first, "round.rs");
    world.agent_git(&first, &["config", "core.fsmonitor", "/bin/false"]);
    fs::write(first.git.join("hooks"), "x").expect("write");

    let second = world.prepare(&folder).await;

    assert_eq!(second, first);
    assert_eq!(world.commit_of(folder.path(), "HEAD"), commit, "imported");
    let head = world.agent_git(&second, &["rev-parse", "HEAD"]);
    assert_eq!(head, commit.as_str());
    assert!(!second.git.join("hooks").exists());
    let config = fs::read_to_string(second.git.join("config")).expect("read");
    assert!(!config.contains("fsmonitor"));
    let old = world.path("data/git/old/shop/pay");
    assert_eq!(fs::read_dir(old).expect("list").count(), 1, "kept a while");
}

#[tokio::test]
async fn work_that_can_not_be_imported_stops_the_next_agent() {
    let world = World::new().await;
    if !has_sandbox(&world.git) {
        return;
    }
    let folder = world.create().await;
    let agent = world.prepare(&folder).await;
    let ask = |words: &[&str]| world.agent_git(&agent, words);
    ask(&["checkout", "--quiet", "-b", "side"]);
    world.agent_work(&agent, "side.rs");
    ask(&["checkout", "--quiet", BRANCH]);
    let refused = Err(GitError::AgentWork);
    assert_eq!(world.folders.prepare_agent(&folder).await, refused, "side");
    assert!(agent.git.exists());

    ask(&["branch", "--quiet", "-D", "side"]);
    ask(&["bisect", "start"]);
    assert_eq!(
        world.folders.prepare_agent(&folder).await,
        refused,
        "bisect"
    );

    let aside = world.folders.put_agent_aside(folder.branch()).await;
    assert_eq!(aside, Ok(()));
    assert!(!agent.git.exists());
    world.prepare(&folder).await;
}

/// The files of a work folder are for its branch, so an agent can't start on
/// another one.
#[tokio::test]
async fn an_agent_only_starts_on_the_branch_of_the_story() {
    let world = World::new().await;
    if !has_sandbox(&world.git) {
        return;
    }
    let folder = world.create().await;
    let git = |words: &[&str]| world.git_in(folder.path(), words);

    git(&["checkout", "--quiet", "--detach"]);
    let other = world.folders.prepare_agent(&folder).await;
    assert_eq!(other, Err(GitError::OtherHead));
    git(&["checkout", "--quiet", BRANCH]);

    git(&["bisect", "start"]);
    let busy = world.folders.prepare_agent(&folder).await;
    let bisect = Busy::Doing(Operation::Bisect);
    assert_eq!(busy, Err(GitError::Busy(bisect)));
}

#[tokio::test]
async fn without_a_sandbox_there_is_no_agent_folder() {
    let mut world = World::new().await;
    let folder = world.create().await;
    world.git = world.git.clone().without_sandbox();
    world.start_again().await;

    let agent = world.folders.prepare_agent(&folder).await;

    assert!(!world.git.has_sandbox());
    assert_eq!(agent, Err(GitError::NoSandbox));
    world.work(&folder, "round.rs");
    world.push(&folder).await.expect("the rest works");
    assert!(world.remove(&folder).await.is_ok());
}

/// Wherever an agent can leave commits, they keep the work folder.
#[tokio::test]
async fn commits_that_only_the_agent_has_keep_the_work_folder() {
    let world = World::new().await;
    if !has_sandbox(&world.git) {
        return;
    }
    for (number, (name, steps, expected)) in HIDDEN.iter().enumerate() {
        let folder = world.create_for(&format!("feat/PAY-{number}")).await;
        world.push(&folder).await.expect("push");
        let agent = world.prepare(&folder).await;
        for step in *steps {
            if let ["write", file, text] = step {
                fs::write(folder.path().join(file), text).expect("write");
            } else {
                world.agent_git(&agent, step);
            }
        }
        assert!(expected.is(&kept(&world, &folder).await), "{name}");
        world
            .folders
            .put_agent_aside(folder.branch())
            .await
            .expect(name);
        assert!(world.remove(&folder).await.is_ok(), "{name}");
    }
}

#[tokio::test]
async fn unfinished_work_of_the_agent_keeps_the_work_folder() {
    let world = World::new().await;
    if !has_sandbox(&world.git) {
        return;
    }
    let folder = world.pushed().await;
    let agent = world.prepare(&folder).await;
    world.agent_git(&agent, &["bisect", "start"]);
    let bisect = Kept::Busy(Busy::Doing(Operation::Bisect));
    assert_eq!(kept(&world, &folder).await, bisect);
    world.agent_git(&agent, &["bisect", "reset"]);

    let module = agent.git.join("modules/lib");
    fs::create_dir_all(&module).expect("folder");
    let modules = Kept::Repos(vec![module]);
    assert_eq!(kept(&world, &folder).await, modules);
}

#[tokio::test]
async fn both_git_folders_go_to_the_trash_and_come_back() {
    let world = World::new().await;
    if !has_sandbox(&world.git) {
        return;
    }
    let folder = world.pushed().await;
    let agent = world.prepare(&folder).await;
    fs::write(agent.git.join("note"), "x").expect("write");

    let trashed = world.remove(&folder).await.expect("remove");

    assert!(!agent.git.exists());
    world.folders.restore(&trashed).await.expect("restore");
    let imported = world.folders.import(&folder).await;
    assert_eq!(imported, Ok(crate::git::Imported::Nothing));
    assert!(agent.git.join("note").exists());
    assert_eq!(world.git_in(folder.path(), &["status", "--porcelain"]), "");

    // That we have moved them is no change of somebody else.
    let trashed = world.remove(&folder).await.expect("remove");
    let later = trashed.since + Duration::from_secs(15 * 24 * 60 * 60);
    assert_eq!(world.folders.clean_up(later).await, Ok(1));
}

#[tokio::test]
async fn what_agents_left_behind_is_deleted_after_two_weeks() {
    let world = World::new().await;
    if !has_sandbox(&world.git) {
        return;
    }
    let folder = world.create().await;
    for _ in 0..3 {
        world.prepare(&folder).await;
    }
    let old = world.path("data/git/old/shop/pay");
    let first = fs::read_dir(&old).expect("list").next().expect("one");
    let first = first.expect("entry").path();
    fs::rename(first, old.join("1000~feat~old")).expect("rename");

    assert_eq!(
        world.folders.clean_up(Timestamp::now()).await,
        Ok(0),
        "no work folder"
    );

    assert_eq!(fs::read_dir(&old).expect("list").count(), 1);

    // One with a commit of its own stays, until the remote has it.
    let agent = world.prepare(&folder).await;
    let commit = world.agent_work(&agent, "round.rs");
    world.prepare(&folder).await;
    let last = &world.folders.old_agents().await.expect("list")[0];
    fs::rename(&last.path, old.join("2000~feat~old")).expect("rename");
    world
        .folders
        .clean_up(Timestamp::now())
        .await
        .expect("clean up");
    assert!(old.join("2000~feat~old").exists());
    assert_eq!(world.commit_of(folder.path(), "HEAD"), commit);
    world.push(&folder).await.expect("push");
    world
        .folders
        .clean_up(Timestamp::now())
        .await
        .expect("clean up");
    assert!(!old.join("2000~feat~old").exists());
}

#[tokio::test]
async fn commits_that_only_the_reflog_has_are_named_for_the_next_agent() {
    let world = World::new().await;
    if !has_sandbox(&world.git) {
        return;
    }
    let folder = world.create().await;
    let agent = world.prepare(&folder).await;
    assert!(agent.left_behind.is_empty());
    let first = world.agent_work(&agent, "round.rs");
    world.agent_git(&agent, &["commit", "--quiet", "--amend", "-m", "better"]);
    let amended = world.agent_git(&agent, &["rev-parse", "HEAD"]);
    world.agent_work(&agent, "gone.rs");
    world.agent_git(&agent, &["reset", "--quiet", "HEAD~1"]);

    let next = world.prepare(&folder).await;

    let named = |commit: &LostCommit| (commit.title.clone(), commit.is_amended);
    let left = &next.left_behind.commits;
    let named: Vec<_> = left.iter().map(named).collect();
    assert_eq!(named.len(), 2, "{named:?}");
    assert!(named.contains(&("gone.rs".to_string(), false)));
    assert!(named.contains(&("round.rs".to_string(), true)));
    assert!(left.iter().any(|commit| commit.id == first));
    assert!(left.iter().all(|commit| commit.date.is_some()));
    assert_eq!(world.commit_of(folder.path(), "HEAD").as_str(), amended);
}

#[tokio::test]
async fn a_pipe_in_the_folder_of_an_agent_is_named() {
    let world = World::new().await;
    if !has_sandbox(&world.git) {
        return;
    }
    let folder = world.create().await;
    let agent = world.prepare(&folder).await;
    assert!(world.agent_runs(&agent, "rm .git/packed-refs; mkfifo .git/packed-refs"));

    let imported = world.folders.import(&folder).await;

    let pipe = agent.git.join("packed-refs");
    assert_eq!(imported, Err(GitError::NotAFile(pipe)));
}

/// A sandbox can't mount anything at a path with a link in it.
#[tokio::test]
async fn all_paths_for_the_sandbox_are_real() {
    let mut world = World::new().await;
    if !has_sandbox(&world.git) {
        return;
    }
    std::os::unix::fs::symlink(world.path("data"), world.path("link")).expect("link");
    let store = Store::open(world.git.clone(), &world.path("link"), &world.repo).await;
    world.folders = WorkFolders::new(store.expect("open"));
    let folder = world.create().await;

    let agent = world.prepare(&folder).await;

    for path in [&agent.folder, &agent.git, &agent.reads[0]] {
        assert_eq!(path, &path.canonicalize().expect("path"));
    }
}

/// Its messages could stop the checks on GitHub, and it was told not to commit.
#[tokio::test]
async fn commits_of_an_agent_that_nobody_watches_are_not_taken_over() {
    let story = Story::new().await;
    if !has_sandbox(&story.world.git) {
        return;
    }
    let folders = &story.world.folders;
    let agent = folders.prepare_unattended(&story.folder).await;
    let agent = agent.expect("should prepare");
    story.world.agent_work(&agent, "round.rs");
    fs::write(story.path("later.rs"), "later\n").expect("write");

    let committed = story.commit(&story.start).await;

    assert_eq!(
        story.parents(&committed),
        std::slice::from_ref(&story.start)
    );
    let message = ["show", "--no-patch", "--format=%B", committed.as_str()];
    assert_eq!(story.git(&message), "work");
    let files = story.files_in(committed.as_str());
    for file in ["round.rs", "later.rs"] {
        assert!(files.contains(&file.to_string()), "{files:?}");
    }
    let old = folders.old_agents().await.expect("list");
    assert_eq!(old.len(), 1, "nothing is lost");
    folders
        .prepare_agent(&story.folder)
        .await
        .expect("the next one");
}

/// Its files are those from before, so nobody would see that something is missing.
#[tokio::test]
async fn a_stash_of_an_agent_that_nobody_watches_is_named_once() {
    let story = Story::new().await;
    if !has_sandbox(&story.world.git) {
        return;
    }
    let folders = &story.world.folders;
    let agent = folders.prepare_unattended(&story.folder).await;
    let agent = agent.expect("should prepare");
    story.write("total.rs", "changed\n");
    story.world.agent_git(&agent, &["stash", "--quiet"]);

    assert_stash_is_named(&story).await;
}

/// Nobody has watched what the agent wrote into the settings of its Git folder.
#[tokio::test]
async fn getting_a_stash_as_the_error_says_starts_nothing_of_the_agent() {
    let story = Story::new().await;
    if !has_sandbox(&story.world.git) {
        return;
    }
    let agent = story.world.folders.prepare_unattended(&story.folder);
    let agent = agent.await.expect("should prepare");
    story.write("total.rs", "changed\n");
    story.world.agent_git(&agent, &["stash", "--quiet"]);
    let (program, traces) = (story.world.path("program"), story.world.path("traces"));
    fs::write(&program, format!("#!/bin/sh\ntouch {}\n", traces.display())).expect("write");
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).expect("mode");
    let config = agent.git.join("config");
    let program = program.display();
    let settings = format!(
        "{}[core]\n\tfsmonitor = {program}\n[uploadpack]\n\tpackObjectsHook = {program}\n",
        fs::read_to_string(&config).expect("read")
    );
    fs::write(&config, settings).expect("write");

    let error = story.world.folders.tree(&story.folder).await;

    let text = error.expect_err("a stash").to_string();
    let commands: Vec<&str> = text.split('"').skip(1).step_by(2).collect();
    assert_eq!(commands.len(), 2, "{text}");
    for command in commands {
        let words: Vec<&str> = command.split(' ').collect();
        assert_eq!(words[0], "git");
        story.git(&words[1..]);
    }
    let file = fs::read_to_string(story.path("total.rs")).expect("read");
    assert_eq!(file, "changed\n");
    assert!(!traces.exists());
}

/// Git may also keep its name in a list, and a list that can't be read hides one.
#[tokio::test]
async fn a_stash_that_could_be_there_is_named_too() {
    let commit = "1".repeat(40);
    let packed = format!("{commit} refs/heads/main\n{commit} refs/stash\n");
    let too_long = "\n".repeat(100_000);
    for (name, text) in [
        ("refs/stash", format!("{commit}\n")),
        ("packed-refs", packed),
        ("packed-refs", too_long),
    ] {
        let story = Story::new().await;
        if !has_sandbox(&story.world.git) {
            return;
        }
        let agent = story.world.folders.prepare_unattended(&story.folder);
        let agent = agent.await.expect("should prepare");
        fs::create_dir_all(agent.git.join("refs")).expect("folder");
        fs::write(agent.git.join(name), text).expect("write");

        assert_stash_is_named(&story).await;
    }
}

async fn assert_stash_is_named(story: &Story) {
    let folders = &story.world.folders;
    let error = folders.tree(&story.folder).await.expect_err("a stash");
    let old = folders.old_agents().await.expect("list");
    assert_eq!(old.len(), 1, "it is kept");
    let (folder, old) = (story.folder.path().into(), old[0].path.clone());
    assert_eq!(error, GitError::Stash { folder, old });
    story.tree().await;
}

/// A fast disk moves several within a millisecond, which is the time in their names.
#[tokio::test]
async fn folders_that_are_put_aside_right_after_each_other_all_stay() {
    let world = World::new().await;
    let git = world.folders.agent_of(BRANCH);
    for number in 0..100 {
        fs::create_dir_all(&git).expect("folder");
        fs::write(git.join("number"), number.to_string()).expect("write");
        world.folders.put_agent_aside(BRANCH).await.expect("aside");
    }

    let old = world.folders.old_agents().await.expect("list");
    let number = |path: &Path| fs::read_to_string(path.join("number")).expect("read");
    let numbers: Vec<_> = old.iter().map(|old| number(&old.path)).collect();
    let newest_first: Vec<_> = (0..100).rev().map(|number| number.to_string()).collect();
    assert_eq!(numbers, newest_first);
}

/// The next one can be an agent that the user talks to.
#[tokio::test]
async fn commits_of_the_next_agent_count_again() {
    let story = Story::new().await;
    if !has_sandbox(&story.world.git) {
        return;
    }
    let folders = &story.world.folders;
    let first = folders.prepare_unattended(&story.folder).await;
    let left = story
        .world
        .agent_work(&first.expect("should prepare"), "round.rs");
    let second = story.world.prepare(&story.folder).await;
    let commit = story.world.agent_work(&second, "next.rs");

    story.tree().await;
    assert_eq!(story.head(), commit);

    // Whoever puts an old one back wants what is in it.
    let old = folders.old_agents().await.expect("list");
    let old = old.last().expect("the first one");
    folders
        .prepare_unattended(&story.folder)
        .await
        .expect("a third");
    folders.restore_agent(old).await.expect("should put back");
    let imported = folders.import(&story.folder).await.expect("should import");
    let theirs = matches!(&imported, Imported::Diverged { theirs, .. } if *theirs == left);
    assert!(theirs, "{imported:?}");
}
