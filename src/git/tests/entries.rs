//! Commits of an agent that are small, but have more files than anyone can list.

use std::fs;
use std::time::{Duration, Instant};

use super::world::{BRANCH, World, has_sandbox};
use crate::git::sizes::{Limits, check_sizes};
use crate::git::stand_in::StandIn;
use crate::git::transfer::{pack, receive};
use crate::git::{AgentGit, Commit, GitError, Imported, TooBig};

/// Commits a folder with twice the same folder, and so on: a million files in
/// 21 small lists.
fn commit_folders(world: &World, agent: &AgentGit) {
    let script = r#"
        id=$(git hash-object -w total.rs); kind="100644 blob"
        for level in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20; do
            id=$(printf "$kind $id\ta\n$kind $id\tb\n" | git mktree) || exit 1
            kind="040000 tree"
        done
        git update-ref HEAD $(git commit-tree -p HEAD -m many $id)"#;
    assert!(world.agent_runs(agent, script));
}

#[tokio::test]
async fn too_many_files_are_not_imported() {
    let world = World::new().await;
    if !has_sandbox(&world.git) {
        return;
    }
    let folder = world.create().await;
    let agent = world.prepare(&folder).await;
    commit_folders(&world, &agent);
    // A later commit without them takes nothing back.
    world.agent_git(&agent, &["commit", "--quiet", "--all", "-m", "less"]);
    let before = world.commit_of(folder.path(), BRANCH);

    let imported = world.folders.import(&folder).await;

    assert_eq!(imported, Err(GitError::TooBig(TooBig::Files)));
    assert_eq!(world.commit_of(folder.path(), BRANCH), before);
    assert_eq!(world.leftovers(), 0);
}

/// A commit that is on no branch is only compared, but that lists files as well.
#[tokio::test]
async fn too_many_files_in_a_lost_commit_are_no_trouble() {
    let world = World::new().await;
    if !has_sandbox(&world.git) {
        return;
    }
    let folder = world.create().await;
    let agent = world.prepare(&folder).await;
    commit_folders(&world, &agent);
    world.agent_git(&agent, &["reset", "--quiet", "--soft", "HEAD~1"]);

    let next = world.prepare(&folder).await;

    let left = next.left_behind.commits;
    assert_eq!(left.len(), 1);
    assert!(!left[0].is_amended);
}

/// Checks the branch of an agent as an import does it.
async fn check(world: &World, agent: &AgentGit, entries: u64, paths: u64) -> Result<(), GitError> {
    let stand_in = StandIn::of_agent(world.folders.store(), &agent.git).await;
    let stand_in = stand_in.expect("stand-in");
    let tip = world.agent_git(agent, &["rev-parse", "HEAD"]);
    let ours = world.commit_of(&agent.folder, BRANCH);
    let limits = Limits {
        entries,
        paths,
        ..Limits::default()
    };
    check_sizes(&stand_in, &format!("{tip}\n^{ours}\n"), limits).await
}

const TOO_MANY: Result<(), GitError> = Err(GitError::TooBig(TooBig::Files));

/// In a commit that is built on nothing, all is new.
#[tokio::test]
async fn files_folders_and_long_paths_count() {
    let world = World::new().await;
    if !has_sandbox(&world.git) {
        return;
    }
    let folder = world.create().await;
    let agent = world.prepare(&folder).await;
    world.agent_git(&agent, &["checkout", "--quiet", "--orphan", "new"]);
    world.agent_work(&agent, "round.rs");

    // `.gitignore`, `round.rs`, `src`, `src/tax.rs` and `total.rs`, each with
    // one more for its end.
    let length = 11 + 9 + 4 + 11 + 9;
    assert_eq!(check(&world, &agent, 5, length).await, Ok(()));
    assert_eq!(check(&world, &agent, 4, length).await, TOO_MANY);
    assert_eq!(check(&world, &agent, 5, length - 1).await, TOO_MANY);
}

/// Or nobody could work in a very large repo.
#[tokio::test]
async fn files_that_the_repo_had_before_do_not_count() {
    let world = World::new().await;
    if !has_sandbox(&world.git) {
        return;
    }
    let folder = world.create().await;
    let agent = world.prepare(&folder).await;
    let git = |words: &[&str]| world.agent_git(&agent, words);

    world.agent_work(&agent, "round.rs");
    assert_eq!(check(&world, &agent, 1, 9).await, Ok(()));
    assert_eq!(check(&world, &agent, 0, 9).await, TOO_MANY);
    assert_eq!(check(&world, &agent, 1, 8).await, TOO_MANY);

    // To take files away adds nothing, but its folder is another one now.
    git(&["reset", "--quiet", "--hard", "HEAD~1"]);
    git(&["rm", "--quiet", "total.rs"]);
    git(&["commit", "--quiet", "-m", "less"]);
    assert_eq!(check(&world, &agent, 0, 0).await, Ok(()));

    // The same files in another place are new ones there.
    git(&["mv", "src", "moved"]);
    git(&["commit", "--quiet", "-m", "move"]);
    assert_eq!(check(&world, &agent, 2, 6 + 13).await, Ok(()));
    assert_eq!(check(&world, &agent, 1, 100).await, TOO_MANY);
}

/// Else an agent could add a million with every import.
#[tokio::test]
async fn files_of_earlier_commits_and_imports_count_together() {
    let world = World::new().await;
    if !has_sandbox(&world.git) {
        return;
    }
    let folder = world.create().await;
    let agent = world.prepare(&folder).await;
    world.agent_work(&agent, "one.rs");
    world.agent_work(&agent, "two.rs");
    assert_eq!(check(&world, &agent, 1, 100).await, TOO_MANY);
    assert_eq!(check(&world, &agent, 2, 14).await, Ok(()));
    world.folders.import(&folder).await.expect("import");
    // Another version of a file is still the same file.
    for text in ["1", "2", "3"] {
        fs::write(folder.path().join("two.rs"), text).expect("write");
        world.agent_git(&agent, &["commit", "--quiet", "--all", "-m", text]);
    }
    assert_eq!(check(&world, &agent, 2, 14).await, Ok(()));
    world.agent_work(&agent, "three.rs");

    assert_eq!(check(&world, &agent, 2, 100).await, TOO_MANY);
    assert_eq!(check(&world, &agent, 3, 23).await, Ok(()));

    // What is at the remote belongs to the repo.
    world.folders.import(&folder).await.expect("import");
    world.push(&folder).await.expect("push");
    world.agent_work(&agent, "four.rs");
    assert_eq!(check(&world, &agent, 1, 8).await, Ok(()));
}

#[tokio::test]
async fn files_that_came_with_a_merge_of_the_base_do_not_count() {
    let world = World::new().await;
    if !has_sandbox(&world.git) {
        return;
    }
    let folder = world.create().await;
    let agent = world.prepare(&folder).await;
    world.agent_work(&agent, "round.rs");
    for name in ["a", "b", "src/c", "src/d"] {
        world.write(&format!("repo/{name}"), "x");
    }
    world.git_in("repo", &["add", "."]);
    world.git_in("repo", &["commit", "--quiet", "-m", "more"]);
    world.git_in("repo", &["push", "--quiet", "origin", "main"]);
    world.folders.store().fetch().await.expect("fetch");
    let main = world.commit_of("remote", "main");
    let merge = ["merge", "--quiet", "-m", "base", main.as_str()];
    world.agent_git(&agent, &merge);

    assert_eq!(check(&world, &agent, 1, 9).await, Ok(()));
    assert_eq!(check(&world, &agent, 0, 9).await, TOO_MANY);
}

/// Git reads them in another way then.
#[tokio::test]
async fn thousands_of_folders_can_be_counted() {
    let world = World::new().await;
    if !has_sandbox(&world.git) {
        return;
    }
    let folder = world.create().await;
    let agent = world.prepare(&folder).await;
    let script = r#"
        id=$(git rev-parse HEAD:total.rs); { cat <<END
commit refs/heads/many
committer A <a@example.com> 0 +0000
data 0
from $(git rev-parse HEAD)
END
        seq -w 3000 | awk -v id=$id '{ print "M 100644 " id " many/" $1 "/f" $1 }'
        } | git fast-import --quiet
        git update-ref HEAD refs/heads/many"#;
    assert!(world.agent_runs(&agent, script));

    let paths = 5 + 3000 * 10 + 3000 * 16;
    assert_eq!(check(&world, &agent, 6001, paths).await, Ok(()));
    assert_eq!(check(&world, &agent, 6000, paths).await, TOO_MANY);
    assert_eq!(check(&world, &agent, 6001, paths - 1).await, TOO_MANY);
}

/// While the commits are checked, the agent can still put false files in the
/// place of its objects. What came over is what counts.
#[tokio::test]
async fn files_are_counted_again_after_the_commits_came_over() {
    let world = World::new().await;
    if !has_sandbox(&world.git) {
        return;
    }
    let folder = world.create().await;
    let agent = world.prepare(&folder).await;
    commit_folders(&world, &agent);
    let tip = world.agent_git(&agent, &["rev-parse", "HEAD"]);
    let tip = Commit::parse(&tip).expect("commit");
    let store = world.folders.store();
    let known = store.without_known().await.expect("known");
    let theirs = StandIn::of_agent(store, &agent.git).await.expect("theirs");
    let packed = pack(&theirs, &format!("{tip}\n{known}"), None).await;
    let packed = packed.expect("pack");
    let own = StandIn::of_folder(store, folder.path()).await.expect("own");

    let received = receive(store, &own, &packed, &[tip], &known).await;

    assert_eq!(received, TOO_MANY);
}

/// The files that the remote has seem to be those of the agent then.
#[tokio::test]
async fn a_false_object_of_the_remote_does_not_help() {
    let world = World::new().await;
    if !has_sandbox(&world.git) {
        return;
    }
    let folder = world.create().await;
    let agent = world.prepare(&folder).await;
    commit_folders(&world, &agent);
    let before = world.commit_of(folder.path(), BRANCH);
    let script = r#"
        file() { git rev-parse "$1^{tree}" | sed 's|^..|.git/objects/&/|'; }
        mkdir -p $(dirname $(file HEAD~1)) && cp $(file HEAD) $(file HEAD~1)"#;
    assert!(world.agent_runs(&agent, script));

    let imported = world.folders.import(&folder).await;

    assert!(imported.is_err(), "{imported:?}");
    assert_eq!(world.commit_of(folder.path(), BRANCH), before);
}

/// Different lists with 140,000 folders each. To read all of them would take
/// far longer, and memory for each entry.
#[tokio::test]
async fn long_lists_are_only_read_up_to_the_limit() {
    const LISTS: usize = 60;
    let world = World::new().await;
    if !has_sandbox(&world.git) {
        return;
    }
    let folder = world.create().await;
    let agent = world.prepare(&folder).await;
    let text = world.agent_git(&agent, &["rev-parse", "HEAD:src"]);
    let id = (0..text.len()).step_by(2);
    let id = id.map(|at| u8::from_str_radix(&text[at..at + 2], 16).expect("ID"));
    let id: Vec<u8> = id.collect();
    let entry = |name: String| [format!("40000 {name}\0").as_bytes(), &id].concat();
    let list: Vec<u8> = (0..140_000)
        .flat_map(|at| entry(format!("f{at:06}")))
        .collect();
    fs::write(folder.path().join("start"), list).expect("write");
    for at in 0..LISTS {
        let file = folder.path().join(format!("end{at}"));
        fs::write(file, entry(format!("g{at}"))).expect("write");
    }
    let script = r#"
        for end in end*; do
            cat start $end | git -c core.compression=1 hash-object -t tree -w --stdin
        done | awk '{ print "040000 tree " $0 "\t" NR }' >lists
        git update-ref HEAD $(git commit-tree -p HEAD -m many $(git mktree <lists))"#;
    assert!(world.agent_runs(&agent, script));
    let (start, before) = (Instant::now(), memory("VmRSS:"));

    let imported = world.folders.import(&folder).await;

    let (time, more) = (start.elapsed(), memory("VmHWM:") - before);
    assert_eq!(imported, TOO_MANY.map(|()| Imported::Nothing));
    assert!(time < Duration::from_secs(5), "{time:?}");
    assert!(more < 100, "{more} MB");
}

/// How much this program uses now (`VmRSS`), or the most so far (`VmHWM`), in MB.
fn memory(which: &str) -> u64 {
    let status = fs::read_to_string("/proc/self/status").expect("Linux");
    let line = status.lines().find_map(|line| line.strip_prefix(which));
    let size = line.expect("size").trim().trim_end_matches(" kB");
    size.parse::<u64>().expect("number") / 1024
}
