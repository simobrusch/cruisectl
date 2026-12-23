//! The user works in a work folder with plain Git, while other repos of an
//! agent are in it. Every setting of theirs that names a program names a trap.

use std::fs;
use std::path::Path;

use super::traps::{HOOKS, SETTINGS, Trapped};
use super::world::{BRANCH, World, has_sandbox};
use crate::git::WorkFolder;

/// The remote gets a submodule `lib`, and the story starts from there.
pub async fn with_submodule(world: &mut World) -> WorkFolder {
    with_submodules(world, &["lib"], "https://example.invalid/lib").await
}

/// With a submodule in each of these places, all from the same address.
pub async fn with_submodules(world: &mut World, paths: &[&str], url: &str) -> WorkFolder {
    let entries = paths.iter().map(|path| {
        let name = path.replace('/', "-");
        format!("[submodule \"{name}\"]\npath = {path}\nurl = {url}\n")
    });
    world.write("repo/.gitmodules", &entries.collect::<String>());
    world.git_in("repo", &["add", ".gitmodules"]);
    move_submodules(world, paths);
    world.link().await;
    world.create().await
}

/// The submodule gets another commit at the remote.
fn move_submodule(world: &World) {
    move_submodules(world, &["lib"]);
}

/// Each gets the newest commit of the remote itself.
pub fn move_submodules(world: &World, paths: &[&str]) {
    let id = world.git_in("repo", &["rev-parse", "HEAD"]);
    for path in paths {
        let entry = format!("160000,{id},{path}");
        let words = ["update-index", "--add", "--cacheinfo", &entry];
        world.git_in("repo", &words);
    }
    world.git_in("repo", &["commit", "--quiet", "-m", "lib"]);
    world.git_in("repo", &["push", "--quiet", "origin", "main"]);
}

/// A repo with commits, changes and all traps.
pub fn trapped_repo(trapped: &Trapped, path: &Path) {
    let world = &trapped.world;
    world.git_in("", &["init", "--quiet", path.to_str().expect("text")]);
    fs::write(path.join("file"), "x").expect("write");
    world.git_in(path, &["add", "."]);
    world.git_in(path, &["commit", "--quiet", "-m", "lib"]);
    let data = path.join(".git");
    for hook in HOOKS {
        let file = data.join("hooks").join(hook);
        fs::create_dir_all(data.join("hooks")).expect("folder");
        fs::copy(&trapped.trap, file).expect("copy");
    }
    fs::write(data.join("info/attributes"), "* filter=evil diff=evil\n").expect("write");
    let mut config = String::from("[core]\nrepositoryformatversion = 0\nbare = false\n");
    // Those with which Git doesn't even start would hide the others.
    let usable = |setting: &&&str| !["{broken}", "worktree"].iter().any(|x| setting.contains(x));
    for setting in SETTINGS.iter().filter(usable) {
        config += &(trapped.filled(setting) + "\n");
    }
    config += "[remote \"origin\"]\nurl = ssh://example.invalid/lib\n\
        fetch = +refs/heads/*:refs/remotes/origin/*\n";
    fs::write(data.join("config"), config).expect("write");
    // As long as before, or Git needs no filter to see the change.
    fs::write(path.join("file"), "y").expect("write");
}

/// Everything that a user does all day. Returns the first command in which a
/// trap was run.
pub fn use_plain_git(trapped: &Trapped, folder: &WorkFolder) -> Option<String> {
    let world = &trapped.world;
    let file = folder.path().join("total.rs");
    trapped.clear();
    let steps: [&[&str]; 27] = [
        &["status"],
        &["fetch"],
        &["pull", "--no-rebase", "--no-edit", "origin", "main"],
        &["status"],
        &["write", "one"],
        &["diff"],
        &["add", "-A"],
        &["status"],
        &["commit", "-m", "one"],
        &["write", "two"],
        &["commit", "-a", "-m", "two"],
        &["write", "three"],
        &["stash"],
        &["stash", "pop"],
        &["write", "new"],
        &["stash", "-u"],
        &["stash", "pop"],
        &["commit", "-a", "-m", "three"],
        &["checkout", "-b", "side", "HEAD~1"],
        &["write", "new"],
        &["commit", "-a", "-m", "side"],
        &["switch", BRANCH],
        &["merge", "--no-edit", "side"],
        &["diff", "HEAD~2"],
        &["checkout", "side"],
        &["checkout", BRANCH],
        &["status"],
    ];
    for words in steps {
        if let ["write", text] = words {
            fs::write(&file, text).expect("write");
            continue;
        }
        let output = world.try_git(folder.path(), words);
        let errors = String::from_utf8_lossy(&output.stderr);
        if let Some(marks) = trapped.marks() {
            return Some(format!("{words:?}: {marks}"));
        }
        assert!(output.status.success(), "{words:?}: {errors}");
    }
    None
}

/// The user's own settings ask Git to go into submodules wherever it can.
fn wish_for_submodules(world: &World) {
    let settings = "[submodule]\nrecurse = true\n[status]\nsubmoduleSummary = true\n\
        [diff]\nsubmodule = diff\n[fetch]\nrecurseSubmodules = true\n";
    world.append("home/settings", settings);
}

const MODULES: &str = "[submodule \"other\"]\npath = lib\nurl = x\nignore = none\n\
    fetchRecurseSubmodules = true\n";

/// As if a sandbox had not covered the folder of the submodule.
#[tokio::test]
async fn git_of_the_user_does_not_enter_a_submodule() {
    let mut trapped = Trapped::new().await;
    let folder = with_submodule(&mut trapped.world).await;
    let world = &trapped.world;
    trapped_repo(&trapped, &folder.path().join("lib"));
    fs::write(folder.path().join(".gitmodules"), MODULES).expect("write");
    wish_for_submodules(world);

    world.folders.guard(&folder).await.expect("guard");
    assert_eq!(use_plain_git(&trapped, &folder), None);

    move_submodule(world);
    world.git_in(folder.path(), &["fetch"]);
    assert_eq!(trapped.marks(), None, "with new commits of the submodule");

    // Without the mark and the settings, Git does.
    let show = ["update-index", "--no-skip-worktree", "lib"];
    world.git_in(folder.path(), &show);
    assert!(use_plain_git(&trapped, &folder).is_some());
    trapped.clear();
    world.folders.guard(&folder).await.expect("guard");
    world.git_in(folder.path(), &["config", "--unset", "submodule.recurse"]);
    let unset = ["config", "--unset", "fetch.recurseSubmodules"];
    world.git_in(folder.path(), &unset);
    let origin = "refs/remotes/origin/main";
    world.git_in(folder.path(), &["update-ref", origin, "origin/main~1"]);
    world.git_in(folder.path(), &["fetch"]);
    assert!(trapped.marks().is_some());
}

/// Git loses the mark on a submodule when it gets another commit.
#[tokio::test]
async fn an_agent_can_put_nothing_into_a_submodule() {
    let mut trapped = Trapped::new().await;
    if !has_sandbox(&trapped.world.git) {
        return;
    }
    let folder = with_submodule(&mut trapped.world).await;
    let world = &trapped.world;
    let agent = world.prepare(&folder).await;
    assert_eq!(agent.submodules, [folder.path().join("lib")]);
    trapped_repo(&trapped, &world.path("evil"));
    wish_for_submodules(world);

    let evil = world.path("evil").display().to_string();
    let copy = format!("cp -r '{evil}/.' lib");
    assert!(!world.agent_runs(&agent, &copy));
    assert!(!world.agent_runs(&agent, "rm -r lib || mv lib away"));
    fs::write(folder.path().join(".gitmodules"), MODULES).expect("write");
    world.folders.guard(&folder).await.expect("guard");
    move_submodule(world);

    assert_eq!(use_plain_git(&trapped, &folder), None);
    let lib = fs::read_dir(folder.path().join("lib")).expect("list");
    assert_eq!(lib.count(), 0);
}

#[tokio::test]
async fn git_of_the_user_does_not_enter_a_repo_of_an_agent() {
    let names = [
        "x",
        "a b ",
        "*[x]?\\y",
        "#n",
        "!k",
        "new\nline",
        "src/deep/in",
        "vendor/a",
        "vendor/b",
        "\"quoted\"\r",
    ];
    let trapped = Trapped::new().await;
    let world = &trapped.world;
    let folder = world.create().await;
    for name in names {
        trapped_repo(&trapped, &folder.path().join(name));
    }
    wish_for_submodules(world);
    // It would add them all, and then look into them.
    world.git_in(folder.path(), &["add", "-A"]);
    trapped.clear();
    world.try_git(folder.path(), &["status"]);
    assert!(trapped.marks().is_some());
    world.git_in(folder.path(), &["reset", "--quiet"]);

    let found = world.folders.guard(&folder).await.expect("guard").repos;

    assert_eq!(found.len(), names.len());
    assert!(found.iter().all(|repo| !repo.is_open), "{found:?}");
    assert_eq!(use_plain_git(&trapped, &folder), None);
    let known = world.git_in(folder.path(), &["ls-files", "--stage"]);
    assert!(!known.contains("160000"), "{known}");
}

/// The variables of a shell can turn off a monitor, but no filter.
#[tokio::test]
async fn filters_of_such_a_repo_do_not_run() {
    let trapped = Trapped::new().await;
    let world = &trapped.world;
    let folder = world.create().await;
    let evil = folder.path().join("x");
    trapped_repo(&trapped, &evil);
    let filter = "[core]\nbare = false\n[filter \"evil\"]\nclean = {trap}\n";
    fs::write(evil.join(".git/config"), trapped.filled(filter)).expect("write");
    world.git_in(folder.path(), &["add", "-A"]);
    trapped.clear();
    world.try_git(folder.path(), &["status"]);
    assert!(trapped.marks().is_some(), "the trap is real");

    // First it is in the index already, and then it isn't.
    world.folders.guard(&folder).await.expect("guard");
    trapped.clear();
    world.git_in(folder.path(), &["status"]);
    assert_eq!(trapped.marks(), None);
    world.git_in(folder.path(), &["reset", "--quiet"]);
    world.folders.guard(&folder).await.expect("guard");
    assert_eq!(use_plain_git(&trapped, &folder), None);
}

/// The user was faster than we were.
#[tokio::test]
async fn a_repo_that_was_added_already_is_named_and_left_alone() {
    let trapped = Trapped::new().await;
    let world = &trapped.world;
    let folder = world.create().await;
    trapped_repo(&trapped, &folder.path().join("x"));
    world.git_in(folder.path(), &["add", "-A"]);
    wish_for_submodules(world);

    let state = world.folders.state(&folder, None).await.expect("state");

    assert_eq!(state.repos.len(), 1);
    assert_eq!(state.repos[0].path, Path::new("x/.git"));
    assert_eq!(use_plain_git(&trapped, &folder), None);
}

#[tokio::test]
async fn a_mark_that_was_lost_comes_back_with_the_next_action() {
    let mut trapped = Trapped::new().await;
    let folder = with_submodule(&mut trapped.world).await;
    let world = &trapped.world;
    trapped_repo(&trapped, &folder.path().join("lib"));
    let git = |words: &[&str]| world.git_in(folder.path(), words);
    let sparse = ["sparse-checkout", "set", "--no-cone", "/*"];
    world.try_git(folder.path(), &sparse);
    git(&["update-index", "--no-skip-worktree", "lib"]);
    for name in ["state", "push", "import"] {
        trapped.clear();
        match name {
            "state" => drop(world.folders.state(&folder, None).await),
            "push" => drop(world.push(&folder).await),
            _ => drop(world.folders.import(&folder).await),
        }
        git(&["status"]);
        assert_eq!(trapped.marks(), None, "{name}");
        git(&["update-index", "--no-skip-worktree", "lib"]);
    }
}

/// Files that look like a repo in the work folder itself.
#[tokio::test]
async fn a_false_repo_in_the_root_runs_nothing() {
    let trapped = Trapped::new().await;
    let world = &trapped.world;
    let folder = world.create().await;
    for name in ["objects", "refs"] {
        fs::create_dir(folder.path().join(name)).expect("folder");
    }
    let trap = trapped.filled("[core]\nbare = false\nworktree = .\nfsmonitor = {trap}");
    fs::write(folder.path().join("HEAD"), "ref: refs/heads/x\n").expect("write");
    fs::write(folder.path().join("config"), trap).expect("write");

    assert_eq!(use_plain_git(&trapped, &folder), None);
}

/// Git takes such a folder for plain files and goes in.
#[tokio::test]
async fn a_false_repo_hides_no_real_one() {
    let trapped = Trapped::new().await;
    let world = &trapped.world;
    let folder = world.create().await;
    let outer = folder.path().join("x");
    for name in ["objects", "refs"] {
        fs::create_dir_all(outer.join(name)).expect("folder");
    }
    fs::write(outer.join("HEAD"), "ref: refs/heads/x\n").expect("write");
    trapped_repo(&trapped, &outer.join("inner"));

    let found = world.folders.guard(&folder).await.expect("guard").repos;

    let paths: Vec<_> = found.iter().map(|repo| repo.path.as_path()).collect();
    assert_eq!(paths, ["x", "x/inner/.git"].map(Path::new));
    assert!(found.iter().all(|repo| !repo.is_open), "{found:?}");
    assert_eq!(use_plain_git(&trapped, &folder), None);
}
