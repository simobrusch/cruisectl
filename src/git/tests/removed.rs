//! What the store remembers for a long time, and how to go on after that.

use std::fmt::Write;
use std::fs;
use std::time::Duration;

use super::rewritten::{REMOVED, based_on_another, clean_main, with_unwanted};
use super::world::{BRANCH, World, has_sandbox};
use crate::git::GitError;
use crate::git::memory::with_end;
use crate::git::program::Times;

/// A new `main` says nothing about the one that was deleted.
#[tokio::test]
async fn a_branch_that_was_deleted_and_made_anew_does_not_bring_back_the_old_one() {
    let world = World::new().await;
    let folder = with_unwanted(&world).await;
    world.push(&folder).await.expect("push");
    let store = world.folders.store();
    let old = world.commit_of("remote", "main~1");
    world.git_in("remote", &["update-ref", "-d", "refs/heads/main"]);
    store.fetch().await.expect("fetch");
    world.git_in("remote", &["update-ref", "refs/heads/main", old.as_str()]);
    world.git_in("remote", &["branch", "-D", BRANCH]);

    let pushed = world.push(&folder).await;

    let Err(GitError::Deleted(branches)) = pushed else {
        panic!("should ask: {pushed:?}");
    };
    let names: Vec<&str> = branches.iter().map(|one| one.name.as_str()).collect();
    assert_eq!(names, [BRANCH], "it has what main had as well");
    assert_eq!(branches[0].commits.len(), 3);
    assert!(!world.has_branch("remote", BRANCH));
}

/// Nobody notes when a tag goes, only when a branch does.
#[tokio::test]
async fn a_deleted_branch_is_remembered_while_a_tag_has_it() {
    let world = World::new().await;
    let (folder, theirs) = based_on_another(&world).await;
    world.git_in("remote", &["tag", "v1", "other"]);
    let store = world.folders.store();
    store.fetch().await.expect("fetch");
    world.git_in("remote", &["branch", "-D", "other"]);
    store.fetch().await.expect("fetch");
    world.git_in("remote", &["tag", "-d", "v1"]);

    let pushed = world.push(&folder).await;

    let Err(GitError::Deleted(branches)) = pushed else {
        panic!("should ask: {pushed:?}");
    };
    assert_eq!(branches[0].name, "other");
    assert_eq!(branches[0].commits[0].id, theirs);
}

/// The words of the message, with an editor that deletes these lines.
async fn rebase(world: &World, folder: &crate::git::WorkFolder, message: &str, deletes: &str) {
    let commands: Vec<&str> = message.split('"').skip(1).step_by(2).collect();
    assert_eq!(commands.len(), 2, "{message}");
    // Two commits are only different if they are from different seconds.
    tokio::time::sleep(Duration::from_millis(1100)).await;
    let editor = format!("sequence.editor=sed -i '/{deletes}/d'");
    for command in commands {
        let words = command.split(' ').skip(1);
        let words: Vec<&str> = ["-c", editor.as_str()].into_iter().chain(words).collect();
        world.git_in(folder.path(), &words);
    }
}

#[tokio::test]
async fn the_message_names_a_rebase_that_takes_the_removed_commit_away() {
    let world = World::new().await;
    let folder = with_unwanted(&world).await;
    clean_main(&world);
    let error = world.push(&folder).await.expect_err("removed");

    rebase(&world, &folder, &error.to_string(), " unwanted$").await;

    world.push(&folder).await.expect("push");
    let log = ["log", "--all", "--format=%s", "--", "unwanted"];
    assert_eq!(world.git_in("remote", &log), "");
    assert_eq!(
        world.git_in("remote", &["show", &format!("{BRANCH}:round.rs")]),
        "round.rs"
    );
}

/// A shared branch that had the story was set back, while `main` never moved.
#[tokio::test]
async fn the_message_names_a_rebase_that_helps_with_own_commits() {
    let world = World::new().await;
    let folder = world.pushed().await;
    world.git_in("remote", &["branch", "staging", BRANCH]);
    world.folders.store().fetch().await.expect("fetch");
    world.git_in("remote", &["branch", "--force", "staging", "main"]);
    world.git_in("remote", &["branch", "-D", BRANCH]);
    let error = world.push(&folder).await.expect_err("removed");
    assert!(matches!(error, GitError::Removed { .. }), "{error:?}");

    rebase(&world, &folder, &error.to_string(), "nothing").await;

    world.push(&folder).await.expect("push");
}

const MANY: usize = 60;

/// Each command takes time, and every push has to fetch.
#[tokio::test]
async fn many_rewritten_branches_do_not_need_a_command_each() {
    let mut world = World::new().await;
    let commit = world.colleague_pushes("main");
    let start = world.commit_of("remote", "main~1");
    let set = |world: &World, id: &str| {
        let list = (0..MANY).fold(String::new(), |mut list, at| {
            let _ = writeln!(list, "update refs/heads/bot/{at} {id}");
            list
        });
        let script = format!(
            "printf '{}' | git update-ref --stdin",
            list.replace('\n', "\\n")
        );
        world.git_in("remote", &["-c", &format!("alias.run=!{script}"), "run"]);
    };
    set(&world, commit.as_str());
    world.folders.store().fetch().await.expect("fetch");
    set(&world, start.as_str());
    let real = std::process::Command::new("sh")
        .args(["-c", "command -v git"])
        .output();
    let real = String::from_utf8(real.expect("sh").stdout).expect("text");
    let log = world.path("calls");
    let script = format!(
        "echo call >>'{}'\nexec {} \"$@\"",
        log.display(),
        real.trim()
    );
    world.script("bin/git", &script);
    let path = std::env::var("PATH").expect("PATH");
    let path = format!("{}:{path}", world.path("bin").display());
    world
        .link_with(&[("PATH", path.as_ref())], Times::default())
        .await;
    fs::write(&log, "").expect("write");

    world.folders.store().fetch().await.expect("fetch");

    let calls = fs::read_to_string(&log).expect("calls").lines().count();
    assert!(calls < 20, "{calls}");
    let store = world.folders.store();
    let removed = world.git_in(store.path(), &REMOVED);
    assert_eq!(removed.lines().count(), MANY, "all are remembered");
    set(&world, commit.as_str());
    store.fetch().await.expect("fetch");
    assert_eq!(
        world.git_in(store.path(), &REMOVED),
        "",
        "all have it again"
    );
}

/// The branch has moved on a lot since, so it takes more than one look.
#[tokio::test]
async fn what_came_back_a_long_way_down_is_forgotten() {
    let world = World::new().await;
    let commit = world.colleague_pushes("main");
    let start = world.commit_of("remote", "main~1");
    let store = world.folders.store();
    for id in [&commit, &start] {
        world.git_in("remote", &["branch", "--force", "bot", id.as_str()]);
        store.fetch().await.expect("fetch");
    }
    assert_ne!(world.git_in(store.path(), &REMOVED), "");
    let mut list = String::new();
    for at in 0..1500 {
        let time = 2_000_000_000 + at;
        let author = format!("committer Sam <sam@example.com> {time} +0000");
        let _ = writeln!(list, "commit refs/heads/bot\n{author}\ndata 1\nx");
        if at == 0 {
            let _ = writeln!(list, "from {commit}");
        }
    }
    fs::write(world.path("list"), list).expect("write");
    let run = "alias.run=!git fast-import --quiet --force <../list";
    world.git_in("remote", &["-c", run, "run"]);

    store.fetch().await.expect("fetch");

    assert_eq!(world.git_in(store.path(), &REMOVED), "");
}

/// More than the store keeps. No story has them, and they are all newer.
pub async fn many_others(world: &World) {
    let store = world.folders.store();
    store.fetch().await.expect("fetch");
    let other = ["commit-tree", "-m", "other", "main^{tree}"];
    let other = world.git_in(store.path(), &other);
    let now = jiff::Timestamp::now().as_millisecond();
    let list = (0..2000).fold(String::new(), |mut list, at| {
        let name = format!("{}/{}/deleted/{other}/bot/{at}", REMOVED[2], now + at);
        let _ = writeln!(list, "create {name} {other}");
        list
    });
    let call = store.call(["update-ref", "--stdin"]);
    store.ask_with(call, list.as_bytes()).await.expect("update");
    store.fetch().await.expect("fetch");
    let kept = world.git_in(store.path(), &REMOVED);
    assert_eq!(kept.lines().count(), 2000);
}

/// All stories have the other branches of the remote as well.
#[tokio::test]
async fn what_a_story_has_is_forgotten_last() {
    let world = World::new().await;
    let folder = with_unwanted(&world).await;
    clean_main(&world);
    let colleague = world.colleague_pushes("main");
    world.git_in("remote", &["branch", "bots", colleague.as_str()]);
    world.folders.store().fetch().await.expect("fetch");
    world.git_in(folder.path(), &["fetch", "--quiet"]);
    world.git_in("remote", &["branch", "-D", "bots"]);
    world.git_in("remote", &["branch", "--force", "main", "main~1"]);

    many_others(&world).await;

    let pushed = world.push(&folder).await;
    let is_removed = matches!(pushed, Err(GitError::Removed { .. }));
    assert!(is_removed, "{pushed:?}");
    // Only the clone knows this one, as a branch of the remote.
    let store = world.folders.store();
    let kept = world.git_in(store.path(), &REMOVED);
    assert!(!kept.contains(colleague.as_str()));
}

#[tokio::test]
async fn what_a_story_in_the_trash_has_is_not_forgotten() {
    let world = World::new().await;
    let folder = with_unwanted(&world).await;
    world.push(&folder).await.expect("push");
    let trashed = world.remove(&folder).await.expect("remove");
    clean_main(&world);
    world.git_in("remote", &["branch", "-D", BRANCH]);

    many_others(&world).await;

    let folder = world.folders.restore(&trashed).await.expect("restore");
    let pushed = world.push(&folder).await;
    let is_removed = matches!(pushed, Err(GitError::Removed { .. }));
    assert!(is_removed, "{pushed:?}");
}

#[tokio::test]
async fn what_a_tag_of_the_remote_has_is_not_forgotten() {
    let world = World::new().await;
    let folder = with_unwanted(&world).await;
    world.git_in("remote", &["tag", "v1", "main"]);
    clean_main(&world);

    many_others(&world).await;

    world.git_in("remote", &["tag", "-d", "v1"]);
    let pushed = world.push(&folder).await;
    let is_removed = matches!(pushed, Err(GitError::Removed { .. }));
    assert!(is_removed, "{pushed:?}");
}

/// The agent has commits that the user took away with a rebase.
#[tokio::test]
async fn work_of_an_agent_brings_nothing_back_unasked() {
    let world = World::new().await;
    if !has_sandbox(&world.git) {
        return;
    }
    let folder = with_unwanted(&world).await;
    let agent = world.prepare(&folder).await;
    world.agent_work(&agent, "agent.rs");
    world.folders.import(&folder).await.expect("import");
    clean_main(&world);
    let error = world.push(&folder).await.expect_err("removed");
    rebase(&world, &folder, &error.to_string(), " unwanted$").await;

    many_others(&world).await;

    let error = world.folders.prepare_agent(&folder).await;
    let error = error.expect_err("it has other commits").to_string();
    assert!(error.contains("removed commits with a rebase"), "{error}");
    let merge = ["merge", "--quiet", "--no-edit", "refs/agent/head"];
    world.git_in(folder.path(), &merge);
    let pushed = world.push(&folder).await;
    let is_removed = matches!(pushed, Err(GitError::Removed { .. }));
    assert!(is_removed, "{pushed:?}");
}

/// The user can put it back, take its commits over and push them.
#[tokio::test]
async fn what_an_old_agent_has_is_not_forgotten() {
    let world = World::new().await;
    if !has_sandbox(&world.git) {
        return;
    }
    let folder = with_unwanted(&world).await;
    let agent = world.prepare(&folder).await;
    world.agent_work(&agent, "agent.rs");
    world.folders.put_agent_aside(BRANCH).await.expect("aside");
    fs::remove_dir_all(folder.path()).expect("delete");
    let unwanted = world.commit_of("repo", "HEAD");
    clean_main(&world);

    many_others(&world).await;

    let store = world.folders.store();
    let kept = world.git_in(store.path(), &REMOVED);
    assert!(kept.contains(unwanted.as_str()), "it is forgotten");
}

/// What the remote removed since is not known then, so each story asks once.
#[tokio::test]
async fn a_damaged_list_is_no_reason_to_push_without_a_question() {
    for damage in ["half", "nothing", "a line", "a letter"] {
        let world = World::new().await;
        let folder = with_unwanted(&world).await;
        let store = world.folders.store();
        let file = store.beside(".before");
        let mut list = with_end(store.refs().await.expect("refs"));
        match damage {
            "half" => list.truncate(list.len() / 2),
            "nothing" => list.clear(),
            "a line" => {
                let end = list.iter().position(|byte| *byte == b'\n');
                list.drain(..=end.expect("line"));
            }
            _ => list[3] = b'x',
        }
        clean_main(&world);
        // As a fetch leaves it that was cut off after it changed the branches.
        let main = world.commit_of("remote", "main");
        world.git_in(
            store.path(),
            &["update-ref", "refs/heads/main", main.as_str()],
        );
        fs::write(&file, list).expect("write");

        let pushed = world.push(&folder).await;

        assert!(
            matches!(pushed, Err(GitError::Deleted(_))),
            "{damage}: {pushed:?}"
        );
    }
}
