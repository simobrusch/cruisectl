//! How repos in a work folder are found, named and ignored.

use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};

use super::plain::{with_submodule, with_submodules};
use super::world::{World, has_sandbox};
use crate::git::{GitError, NestedRepo, WorkFolder};

async fn found(world: &World, folder: &WorkFolder) -> Vec<NestedRepo> {
    world.folders.guard(folder).await.expect("guard").repos
}

fn paths(repos: &[NestedRepo]) -> Vec<&Path> {
    repos.iter().map(|repo| repo.path.as_path()).collect()
}

#[tokio::test]
async fn repos_that_are_no_submodules_are_named() {
    let mut world = World::new().await;
    let folder = with_submodule(&mut world).await;
    let inside = |name: &str| folder.path().join(name);
    assert_eq!(found(&world, &folder).await, []);

    // As `git submodule update` does it.
    fs::create_dir(inside(".git/modules")).expect("folder");
    let modules = inside(".git/modules/lib");
    let modules = modules.to_str().expect("text");
    let words = ["init", "--quiet", "--separate-git-dir", modules, "lib"];
    world.git_in(folder.path(), &words);
    assert_eq!(found(&world, &folder).await, [], "a real submodule");

    // The agent replaces it, and makes some more.
    world.git_in(folder.path(), &["init", "--quiet", "target/x"]);
    world.git_in(folder.path(), &["init", "--quiet", "--bare", "src/bare"]);
    fs::write(inside("lib/.git"), "gitdir: ../target/x/.git\n").expect("write");
    fs::create_dir_all(inside("src/apart")).expect("folder");
    fs::write(inside("src/apart/HEAD"), "ref: refs/heads/x\n").expect("write");
    fs::write(inside("src/apart/commondir"), "../../target/x/.git\n").expect("write");
    let words = ["rev-parse", "--git-dir"];
    let git = world.git_in(inside("src/apart"), &words);
    assert_eq!(git, ".", "Git takes it for a repo");

    let repos = found(&world, &folder).await;
    let expected = ["lib/.git", "src/apart", "src/bare", "target/x/.git"];
    assert_eq!(paths(&repos), expected.map(Path::new));
    let state = world.folders.state(&folder, None).await.expect("state");
    assert_eq!(state.repos, repos);
}

#[tokio::test]
async fn the_users_list_of_ignored_files_stays() {
    let world = World::new().await;
    let folder = world.create().await;
    let list = folder.path().join(".git/info/exclude");
    let own = b"*.tmp\n!x\n\xff\nlast";
    fs::write(&list, own).expect("write");
    world.git_in(folder.path(), &["init", "--quiet", "x"]);

    assert!(!found(&world, &folder).await[0].is_open, "comes after `!x`");
    let once = fs::read(&list).expect("read");
    assert!(once.starts_with(own) && once.len() > own.len());
    found(&world, &folder).await;
    assert_eq!(fs::read(&list).expect("read"), once, "only once");

    fs::remove_dir_all(folder.path().join("x")).expect("delete");
    found(&world, &folder).await;
    assert_eq!(fs::read(&list).expect("read"), b"*.tmp\n!x\n\xff\nlast\n");
}

/// Git asks a `.gitignore` before any other list.
#[tokio::test]
async fn a_repo_that_can_not_be_ignored_is_marked_as_open() {
    let world = World::new().await;
    let folder = world.create().await;
    world.git_in(folder.path(), &["init", "--quiet", "x"]);
    world.git_in(folder.path(), &["init", "--quiet", "y"]);
    fs::write(folder.path().join(".gitignore"), "!/x/\n").expect("write");

    let repos = found(&world, &folder).await;

    let open: Vec<bool> = repos.iter().map(|repo| repo.is_open).collect();
    assert_eq!(paths(&repos), ["x/.git", "y/.git"].map(Path::new));
    assert_eq!(open, [true, false]);
}

/// No list counts for a path that Git knows.
#[tokio::test]
async fn a_repo_in_the_place_of_a_known_file_is_marked_as_open() {
    let world = World::new().await;
    let folder = world.create().await;
    fs::remove_file(folder.path().join("total.rs")).expect("delete");
    for name in ["total.rs", "x"] {
        world.git_in(folder.path(), &["init", "--quiet", name]);
    }
    let empty = ["commit", "--quiet", "--allow-empty", "-m", "x"];
    world.git_in(folder.path().join("total.rs"), &empty);

    let repos = found(&world, &folder).await;

    let open: Vec<bool> = repos.iter().map(|repo| repo.is_open).collect();
    assert_eq!(paths(&repos), ["total.rs/.git", "x/.git"].map(Path::new));
    assert_eq!(open, [true, false]);
    world.git_in(folder.path(), &["add", "-A"]);
    let known = world.git_in(folder.path(), &["ls-files", "--stage", "total.rs"]);
    assert!(known.starts_with("160000"), "or it would not be open");
}

/// `git submodule foreach` goes in there, whatever our marks say.
#[tokio::test]
async fn a_repo_in_the_place_of_a_submodule_is_marked_as_open() {
    let mut world = World::new().await;
    let places = [
        "vendor/lib",
        "vendor/bare",
        "vendor/elsewhere",
        "vendor/real",
    ];
    let folder = with_submodules(&mut world, &places, "https://example.invalid/lib").await;
    let inside = |name: &str| folder.path().join(name);
    let git = |words: &[&str]| world.git_in(folder.path(), words);
    git(&["init", "--quiet", "vendor/lib"]);
    git(&["init", "--quiet", "--bare", "vendor/bare"]);
    git(&["init", "--quiet", "vendor/x"]);
    fs::write(inside("vendor/elsewhere/.git"), "gitdir: ../x/.git\n").expect("write");
    fs::create_dir(inside(".git/modules")).expect("folder");
    let modules = inside(".git/modules/real");
    let modules = modules.to_str().expect("text");
    git(&[
        "init",
        "--quiet",
        "--separate-git-dir",
        modules,
        "vendor/real",
    ]);

    let repos = found(&world, &folder).await;

    let expected = [
        ("vendor/bare", true),
        ("vendor/elsewhere/.git", true),
        ("vendor/lib/.git", true),
        ("vendor/x/.git", false),
    ];
    let found: Vec<_> = repos
        .iter()
        .map(|x| (x.path.as_path(), x.is_open))
        .collect();
    assert_eq!(found, expected.map(|(path, open)| (Path::new(path), open)));
    let state = world.folders.state(&folder, None).await.expect("state");
    assert_eq!(state.repos, repos);
}

/// Work in a folder that Git knows must not vanish from `git status`.
#[tokio::test]
async fn a_repo_in_a_known_folder_hides_no_files() {
    let world = World::new().await;
    let folder = world.create().await;
    world.git_in(folder.path(), &["init", "--quiet", "src"]);
    fs::write(folder.path().join("src/new.rs"), "x").expect("write");

    let repos = found(&world, &folder).await;

    assert_eq!(paths(&repos), [Path::new("src/.git")]);
    assert!(!repos[0].is_open);
    let status = world.git_in(folder.path(), &["status", "--porcelain"]);
    assert_eq!(status, "?? src/new.rs");
    world.git_in(folder.path(), &["add", "-A"]);
    let known = world.git_in(folder.path(), &["ls-files", "--stage"]);
    assert!(!known.contains("160000"));
}

#[tokio::test]
async fn a_link_in_the_place_of_a_submodule_stops_the_next_agent() {
    let mut world = World::new().await;
    if !has_sandbox(&world.git) {
        return;
    }
    let folder = with_submodule(&mut world).await;
    let lib = folder.path().join("lib");
    fs::remove_dir(&lib).expect("delete");
    symlink(world.path("home"), &lib).expect("link");

    let agent = world.folders.prepare_agent(&folder).await;

    assert_eq!(agent, Err(GitError::Link(PathBuf::from("lib"))));
}

/// The user's Git may be at work at any moment.
#[tokio::test]
async fn the_guard_waits_for_no_lock() {
    let mut world = World::new().await;
    let folder = with_submodule(&mut world).await;
    let git = |words: &[&str]| world.git_in(folder.path(), words);
    git(&["update-index", "--no-skip-worktree", "lib"]);
    git(&["init", "--quiet", "x"]);
    let lock = folder.path().join(".git/index.lock");
    fs::write(&lock, "").expect("write");
    let start = std::time::Instant::now();

    let first = world.folders.guard(&folder).await.expect("guard");

    assert!(start.elapsed() < std::time::Duration::from_secs(2));
    assert!(!first.is_done && lock.exists());
    let state = world.folders.state(&folder, None).await.expect("state");
    assert!(!state.is_guarded);
    assert_eq!(first.repos.len(), 1);
    assert_eq!(git(&["ls-files", "-v", "lib"]), "H lib");
    let status = git(&["status", "--porcelain"]);
    assert!(!status.contains('x'), "ignored already: {status}");
    fs::remove_file(&lock).expect("delete");
    let state = world.folders.state(&folder, None).await.expect("state");
    assert!(state.is_guarded);
    git(&["update-index", "--no-skip-worktree", "lib"]);
    assert!(world.folders.guard(&folder).await.expect("guard").is_done);
    assert_eq!(git(&["ls-files", "-v", "lib"]), "S lib");
}

/// Otherwise an agent could keep the guard away from all others.
#[tokio::test]
async fn folders_that_can_not_be_looked_into_are_named() {
    let world = World::new().await;
    let folder = world.create().await;
    world.git_in(folder.path(), &["init", "--quiet", "z"]);
    let deep: PathBuf = std::iter::repeat_n("d", 210).collect();
    fs::create_dir_all(folder.path().join(&deep)).expect("folders");
    let closed = folder.path().join("closed");
    fs::create_dir(&closed).expect("folder");
    let mode = |mode| fs::set_permissions(&closed, fs::Permissions::from_mode(mode));
    mode(0o000).expect("close");

    let guarded = world.folders.guard(&folder).await;

    mode(0o755).expect("open");
    let guarded = guarded.expect("guard");
    assert_eq!(paths(&guarded.repos), [Path::new("z/.git")]);
    assert_eq!(guarded.unseen[0], Path::new("closed"));
    assert!(deep.starts_with(&guarded.unseen[1]));
}

/// Git would wait for what comes out of it, and so would we.
#[tokio::test]
async fn a_pipe_that_git_would_read_is_named() {
    let world = World::new().await;
    let folder = world.create().await;
    for name in ["src/.gitignore", "src/.gitattributes"] {
        let pipe = folder.path().join(name);
        world.git_in(folder.path(), &["init", "--quiet", "x"]);
        let made = std::process::Command::new("mkfifo").arg(&pipe).status();
        assert!(made.expect("mkfifo").success());

        let state = world.folders.state(&folder, None).await;

        assert_eq!(state, Err(GitError::NotAFile(PathBuf::from(name))));
        let listed = fs::read_to_string(folder.path().join(".git/info/exclude"));
        assert!(listed.expect("read").contains("/x/"), "protected first");
        fs::remove_file(&pipe).expect("delete");
    }
}
