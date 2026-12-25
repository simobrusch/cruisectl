//! The files of a commit in a folder of their own.

use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};

use super::story::Story;
use crate::git::{GitError, Tree};

async fn copy(story: &Story) -> (Tree, PathBuf) {
    let to = story.world.path("copy");
    let _ = fs::remove_dir_all(&to);
    fs::create_dir(&to).expect("folder");
    let copied = story.world.folders.copy(&story.folder, &to).await;
    (copied.expect("should copy"), to)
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
    // The Git folder of an agent is shown there.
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

    let copied = story.world.folders.copy(&story.folder, &to).await;

    assert!(matches!(copied, Err(GitError::File { .. })), "{copied:?}");
    assert_eq!(read(&to, "total.rs"), None);
}
