//! The files of a commit in a folder of their own.

use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};

use super::story::Story;
use super::world::BRANCH;
use crate::git::{AgentGit, Commit, Copied, GitError, Tree};

/// An empty folder in the place of the last one.
fn empty(story: &Story, name: &str) -> PathBuf {
    let folder = story.world.path(name);
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir(&folder).expect("folder");
    folder
}

async fn try_copy(story: &Story) -> Copied {
    let (to, git) = (empty(story, "copy"), empty(story, "copy-git"));
    let copied = story.world.folders.copy(&story.folder, &to, &git).await;
    copied.expect("should copy")
}

async fn copy(story: &Story) -> (Tree, PathBuf) {
    let Copied { tree, git } = try_copy(story).await;
    (tree, git.folder)
}

fn read(folder: &Path, name: &str) -> Option<String> {
    fs::read_to_string(folder.join(name)).ok()
}

#[tokio::test]
async fn a_copy_has_exactly_the_files_that_a_commit_would_have() {
    let story = Story::new().await;
    story.write("total.rs", "changed\n");
    story.write("new.rs", "new\n");
    story.write("run.log", "ignored\n");
    fs::remove_file(story.path("src/tax.rs")).expect("delete");
    story.write("run.sh", "exit 0\n");
    let mode = PermissionsExt::from_mode(0o755);
    fs::set_permissions(story.path("run.sh"), mode).expect("chmod");
    symlink("total.rs", story.path("link.rs")).expect("link");

    let (tree, copy) = copy(&story).await;

    assert_eq!(read(&copy, "total.rs").as_deref(), Some("changed\n"));
    assert_eq!(read(&copy, "new.rs").as_deref(), Some("new\n"));
    assert_eq!(read(&copy, "link.rs").as_deref(), Some("changed\n"));
    assert_eq!(read(&copy, "run.log"), None);
    assert_eq!(read(&copy, "src/tax.rs"), None);
    let script = fs::metadata(copy.join("run.sh")).expect("a file");
    assert_eq!(script.permissions().mode() & 0o111, 0o111);
    // The one that belongs to the copy is shown there.
    let git = fs::read_dir(copy.join(".git")).expect("a folder");
    assert_eq!(git.count(), 0);
    let committed = story.try_commit(&story.start).await.expect("commit");
    assert_eq!(committed.tree, tree);
}

/// The commit has the file, whether it is in the folder or not.
#[tokio::test]
async fn a_file_that_git_should_not_look_at_is_in_the_copy_too() {
    let story = Story::new().await;
    let before = story.read("src/tax.rs");
    story.git(&["update-index", "--skip-worktree", "src/tax.rs"]);
    fs::remove_file(story.path("src/tax.rs")).expect("delete");

    let (tree, copy) = copy(&story).await;

    assert_eq!(read(&copy, "src/tax.rs"), before);
    assert_eq!(tree, story.tree().await);
}

#[tokio::test]
async fn a_copy_changes_nothing_in_the_work_folder() {
    let story = Story::new().await;
    story.write("new.rs", "new\n");
    let objects = || story.git(&["count-objects"]);
    let (before, index) = (objects(), fs::read(story.path(".git/index")).expect("read"));

    let (_, copy) = copy(&story).await;
    fs::write(copy.join("new.rs"), "from a test\n").expect("write");

    assert_eq!(story.read("new.rs").as_deref(), Some("new\n"));
    assert_eq!(objects(), before);
    assert_eq!(fs::read(story.path(".git/index")).expect("read"), index);
    assert_eq!(story.world.leftovers(), 0);
}

#[tokio::test]
async fn a_folder_with_something_in_it_gets_no_copy() {
    let story = Story::new().await;
    let to = story.world.path("copy");
    fs::create_dir(&to).expect("folder");
    fs::write(to.join("left.rs"), "from before\n").expect("write");

    let git = empty(&story, "copy-git");
    let copied = story.world.folders.copy(&story.folder, &to, &git).await;

    assert!(matches!(copied, Err(GitError::File { .. })), "{copied:?}");
    assert_eq!(read(&to, "total.rs"), None);
}

/// Tests ask it for the names of all files, or whether generated ones have changed.
#[tokio::test]
async fn git_in_the_copy_knows_exactly_its_files() {
    let story = Story::new().await;
    story.write("before.rs", "from an earlier step\n");
    let tip = story.commit(&story.start).await;
    story.write("total.rs", "changed\n");
    story.write("new.rs", "new\n");
    story.write("run.log", "ignored\n");
    fs::remove_file(story.path("src/tax.rs")).expect("delete");

    let Copied { tree, git } = try_copy(&story).await;

    let ask = |words: &[&str]| story.world.agent_git(&git, words);
    // This one compares the times of the files and doesn't look into them.
    assert_eq!(ask(&["diff-files", "--name-only"]), "");
    assert_eq!(
        ask(&["status", "--porcelain"]),
        "A  new.rs\nD  src/tax.rs\nM  total.rs"
    );
    assert_eq!(ask(&["write-tree"]), tree.as_str());
    assert_eq!(ask(&["rev-parse", "HEAD"]), tip.as_str());
    assert_eq!(ask(&["branch", "--show-current"]), BRANCH);
    assert_eq!(ask(&["config", "user.name"]), "Robin");
    ask(&["fsck", "--strict"]);
}

/// Otherwise the commit of a test would be pushed with the story, and a tag would keep
/// the next agent from its work.
#[tokio::test]
async fn what_tests_do_with_git_ends_with_the_copy() {
    let story = Story::new().await;
    story.write("new.rs", "new\n");
    let refs = || story.git(&["for-each-ref"]);
    let before = refs();

    let AgentGit { folder, git, .. } = try_copy(&story).await.git;
    let ask = |words: &[&str]| {
        let place = ["--git-dir", git.to_str().expect("text"), "--work-tree", "."];
        story.world.git_in(&folder, &[&place, words].concat())
    };
    ask(&["commit", "--quiet", "-m", "from a test"]);
    ask(&["tag", "-a", "-m", "a tag", "tested"]);
    fs::write(folder.join("total.rs"), "changed\n").expect("write");
    ask(&["stash", "--quiet"]);

    assert_eq!(refs(), before);
    let commit = story.commit(&story.start).await;
    assert_eq!(story.parents(&commit), std::slice::from_ref(&story.start));
}

/// Whoever reviews a commit must not see what came after it.
#[tokio::test]
async fn a_copy_of_a_commit_has_only_what_that_commit_has() {
    let story = Story::new().await;
    story.write("new.rs", "new\n");
    let commit = story.commit(&story.start).await;
    story.write("total.rs", "of a later commit\n");
    story.commit(&commit).await;
    story.write("later.rs", "in no commit\n");
    story.write("run.log", "ignored\n");
    let refs = || story.git(&["for-each-ref"]);
    let (before, now) = (refs(), story.tree().await);
    let (to, git) = (empty(&story, "copy"), empty(&story, "copy-git"));

    let folders = &story.world.folders;
    let copied = folders.copy_commit(&story.folder, &commit, &to, &git).await;

    let Copied { tree, git } = copied.expect("should copy");
    assert_eq!(read(&to, "new.rs").as_deref(), Some("new\n"));
    assert_ne!(
        read(&to, "total.rs").as_deref(),
        Some("of a later commit\n")
    );
    assert_eq!(read(&to, "later.rs"), None);
    assert_eq!(read(&to, "run.log"), None);
    let ask = |words: &[&str]| story.world.agent_git(&git, words);
    assert_eq!(ask(&["status", "--porcelain"]), "");
    assert_eq!(ask(&["rev-parse", "HEAD"]), commit.as_str());
    assert_eq!(ask(&["rev-parse", "HEAD^{tree}"]), tree.as_str());
    assert_eq!(ask(&["branch", "--show-current"]), BRANCH);
    assert_eq!((refs(), story.tree().await), (before, now));
}

#[tokio::test]
async fn a_commit_that_is_gone_gets_no_copy() {
    let story = Story::new().await;
    let (to, git) = (empty(&story, "copy"), empty(&story, "copy-git"));
    let gone = Commit::parse(&"5".repeat(40)).expect("a commit");

    let folders = &story.world.folders;
    let copied = folders.copy_commit(&story.folder, &gone, &to, &git).await;

    assert!(matches!(copied, Err(GitError::NoCommit(_))), "{copied:?}");
}
