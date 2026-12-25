//! Main comes into the branch of a story.

use std::fs;
use std::path::PathBuf;

use super::finish::in_conflict;
use super::story::Story;
use super::world::World;
use crate::git::program::Times;
use crate::git::{Committed, GitError, MainMerged, Operation, Refused};

fn refused<T>(why: Refused) -> Result<T, GitError> {
    Err(GitError::Refused(why))
}

fn done(merged: Result<MainMerged, GitError>) -> Committed {
    match merged {
        Ok(MainMerged::Done(committed)) => committed,
        merged => panic!("{merged:?}"),
    }
}

pub fn conflict(merged: Result<MainMerged, GitError>) -> Vec<PathBuf> {
    match merged {
        Ok(MainMerged::Conflict { files, .. }) => files,
        merged => panic!("{merged:?}"),
    }
}

#[tokio::test]
async fn main_comes_in_with_a_commit_of_its_own() {
    let story = Story::with_files(&[("old.rs", "old\n")]).await;
    story.write("total.rs", "ours\n");
    let ours = story.commit(&story.start).await;
    story.write("run.log", "ignored\n");
    let files = [("src/tax.rs", "taxes\n"), ("new/a.rs", "a\n")];
    let main = story.main_moves(&files, &["old.rs"]).await;

    let merged = done(story.merge(&ours, &main).await);

    let commit = merged.commit.expect("a commit");
    assert_eq!(story.head(), commit);
    assert_eq!(story.parents(&commit), [ours.clone(), main.clone()]);
    assert_eq!(story.read("total.rs").as_deref(), Some("ours\n"));
    assert_eq!(story.read("src/tax.rs").as_deref(), Some("taxes\n"));
    assert_eq!(story.read("new/a.rs").as_deref(), Some("a\n"));
    assert_eq!(story.read("old.rs"), None);
    assert_eq!(story.read("run.log").as_deref(), Some("ignored\n"));
    assert_eq!(story.status(), "");
    assert_eq!(story.tree().await, merged.tree);
    let title = story.git(&["show", "-s", "--format=%an: %s"]);
    assert_eq!(title, "Robin: Merge main into feat/PAY-142-round-totals");
    assert_eq!(
        story.world.folders.half_merge(&story.folder).await,
        Ok(None)
    );

    // As after a crash, and then with nothing new.
    let again = done(story.merge(&ours, &main).await);
    assert_eq!(again.commit, Some(commit.clone()));
    assert_eq!(story.merge(&commit, &main).await, Ok(MainMerged::Nothing));
    assert_eq!(story.world.push(&story.folder).await, Ok(commit));
}

#[tokio::test]
async fn a_conflict_waits_for_someone_to_solve_it() {
    let (story, ours, main) = in_conflict().await;
    let folders = &story.world.folders;

    let half = folders.half_merge(&story.folder).await.expect("look");
    let half = half.expect("a merge");
    assert_eq!((&half.ours, &half.main), (&ours, &main));
    assert_eq!(half.files, [PathBuf::from("total.rs")]);
    assert!(half.is_ready);
    let text = story.read("total.rs").expect("text");
    assert_eq!(
        text,
        format!("<<<<<<< {ours}\nours\n=======\ntheirs\n>>>>>>> {main}\n")
    );
    assert_eq!(story.read("added.rs").as_deref(), Some("added\n"));
    assert_eq!(story.head(), ours, "nothing is committed");
    let state = folders.state(&story.folder, None).await.expect("state");
    assert_eq!(state.doing, Some(Operation::Merge));
    let busy = Err(GitError::Refused(Refused::MergeWaits));
    assert_eq!(story.try_commit(&ours).await, busy);

    story.write("total.rs", "ours\ntheirs\n");
    story.write("more.rs", "more\n");
    let tree = story.tree().await;
    let committed = story.finish(&ours, &main).await.expect("finish");

    let commit = committed.commit.expect("a commit");
    assert_eq!(committed.tree, tree);
    assert_eq!(story.parents(&commit), [ours.clone(), main.clone()]);
    let files = story.files_in("HEAD");
    for file in ["added.rs", "kept.log", "mine.rs", "more.rs"] {
        assert!(files.contains(&file.into()), "{file}");
    }
    assert!(!files.contains(&"old.rs".into()));
    assert_eq!(story.status(), "");
    assert_eq!(folders.half_merge(&story.folder).await, Ok(None));
    // As after a crash.
    let again = story.finish(&ours, &main).await.expect("finish");
    assert_eq!(again.commit, Some(commit.clone()));
    assert_eq!(
        story.finish(&commit, &main).await,
        refused(Refused::NoMerge)
    );
}

#[tokio::test]
async fn files_in_the_way_of_main_are_not_replaced() {
    let story = Story::new().await;
    for (file, text) in [
        ("run.log", "mine\n"),
        ("target", "mine\n"),
        (".env", "X=1\n"),
    ] {
        story.write(file, text);
    }
    let files = [
        ("run.log", "main\n"),
        ("target/a", "main\n"),
        (".env", "main\n"),
        ("fine.rs", "main\n"),
    ];
    let main = story.main_moves(&files, &[]).await;

    let merged = story.merge(&story.start, &main).await;

    let way = [".env", "run.log", "target"].map(PathBuf::from).to_vec();
    assert_eq!(merged, refused(Refused::InTheWay(way)));
    assert_eq!(story.read("run.log").as_deref(), Some("mine\n"));
    assert_eq!(story.read("target").as_deref(), Some("mine\n"));
    assert_eq!(story.read(".env").as_deref(), Some("X=1\n"));
    assert_eq!(story.read("fine.rs"), None);
    assert_eq!(story.head(), story.start);
    assert_eq!(
        story.world.folders.half_merge(&story.folder).await,
        Ok(None)
    );
}

/// Main makes a file of a folder that has ignored files, and changes a file
/// that the user hides from Git.
#[tokio::test]
async fn hidden_work_is_in_the_way_too() {
    let story = Story::with_files(&[("lib/a.rs", "a\n")]).await;
    story.write("lib/run.log", "mine\n");
    story.git(&["update-index", "--assume-unchanged", "total.rs"]);
    story.write("total.rs", "only here\n");
    fs::remove_file(story.world.path("repo/lib/a.rs")).expect("delete");
    fs::remove_dir(story.world.path("repo/lib")).expect("delete");
    let files = [("lib", "a file now\n"), ("total.rs", "main\n")];
    let main = story.main_moves(&files, &[]).await;

    let merged = story.merge(&story.start, &main).await;

    let way = ["lib/run.log", "total.rs"].map(PathBuf::from).to_vec();
    assert_eq!(merged, refused(Refused::InTheWay(way)));
    assert_eq!(story.read("lib/run.log").as_deref(), Some("mine\n"));
    assert_eq!(story.read("total.rs").as_deref(), Some("only here\n"));
}

/// The folder `target` is ignored, and an agent has put a link there.
#[tokio::test]
async fn main_is_not_written_through_a_link() {
    let story = Story::new().await;
    fs::create_dir(story.world.path("outside")).expect("folder");
    let link = story.path("target");
    std::os::unix::fs::symlink(story.world.path("outside"), link).expect("link");
    story.write(".gitignore", "target*\n*.log\n");
    let ours = story.commit(&story.start).await;
    let main = story.main_moves(&[("target/a", "main\n")], &[]).await;

    let merged = story.merge(&ours, &main).await;

    assert_eq!(merged, refused(Refused::InTheWay(vec!["target".into()])));
    assert!(!story.world.path("outside/a").exists());
}

#[tokio::test]
async fn open_changes_have_to_be_committed_first() {
    let story = Story::new().await;
    let main = story.main_moves(&[("src/tax.rs", "main\n")], &[]).await;
    story.write("new.rs", "new\n");
    let open = story.merge(&story.start, &main).await;
    assert_eq!(open, refused(Refused::OpenChanges));

    // Someone committed it, but the loop hasn't looked at that yet.
    story.git(&["add", "new.rs"]);
    story.git(&["commit", "--quiet", "-m", "new"]);
    let unknown = story.merge(&story.start, &main).await;
    assert_eq!(unknown, refused(Refused::OpenChanges));

    // Staged in another version than the one in the folder.
    let head = story.head();
    story.write("total.rs", "staged\n");
    story.git(&["add", "total.rs"]);
    story.write("total.rs", "one\n");
    let staged = story.merge(&head, &main).await;
    assert_eq!(staged, Err(GitError::Staged(vec!["total.rs".into()])));
    assert_eq!(story.git(&["show", ":total.rs"]), "staged");
    assert_eq!(story.read("src/tax.rs").as_deref(), Some("two\n"));
}

/// Attributes come with the files of an agent. `union` would keep both lines
/// without a word, and short marks would not be found again.
#[tokio::test]
async fn attributes_do_not_hide_a_conflict() {
    let story = Story::new().await;
    story.write(".gitattributes", "* merge=union conflict-marker-size=2\n");
    story.write("total.rs", "ours\n");
    let ours = story.commit(&story.start).await;
    let main = story.main_moves(&[("total.rs", "theirs\n")], &[]).await;

    let files = conflict(story.merge(&ours, &main).await);

    assert_eq!(files, [PathBuf::from("total.rs")]);
    assert!(
        story
            .read("total.rs")
            .expect("text")
            .starts_with("<<<<<<< ")
    );
}

#[tokio::test]
async fn only_a_commit_of_the_remote_is_merged() {
    let story = Story::new().await;
    story.world.write("repo/new.rs", "new\n");
    story.world.git_in("repo", &["add", "."]);
    story
        .world
        .git_in("repo", &["commit", "--quiet", "-m", "only here"]);
    let local = story.world.commit_of("repo", "HEAD");

    let merged = story.merge(&story.start, &local).await;

    assert_eq!(merged, Err(GitError::NoCommit(local.to_string())));
}

/// As with `git sparse-checkout`.
#[tokio::test]
async fn files_that_the_user_left_out_do_not_come_back() {
    let story = Story::new().await;
    story.git(&["update-index", "--skip-worktree", "src/tax.rs"]);
    fs::remove_file(story.path("src/tax.rs")).expect("delete");
    let main = story.main_moves(&[("src/tax.rs", "taxes\n")], &[]).await;

    let merged = done(story.merge(&story.start, &main).await);

    assert_eq!(story.read("src/tax.rs"), None);
    assert_eq!(story.git(&["show", "HEAD:src/tax.rs"]), "taxes");
    assert_eq!(story.git(&["ls-files", "-v", "src"]), "S src/tax.rs");
    assert_eq!(story.tree().await, merged.tree);
}

#[tokio::test]
async fn submodules_of_main_come_in_without_a_look_inside() {
    let story = Story::new().await;
    let entry = format!("160000,{},lib", "1".repeat(40));
    let repo = |words: &[&str]| story.world.git_in("repo", words);
    repo(&["update-index", "--add", "--cacheinfo", &entry]);
    let main = story.push_main("with a submodule").await;

    let commit = done(story.merge(&story.start, &main).await).commit;

    let commit = commit.expect("a commit");
    assert_eq!(story.git(&["ls-files", "-v", "lib"]), "S lib");
    story.write("new.rs", "new\n");
    let next = story.commit(&commit).await;
    let changed = story.git(&["show", "--format=", "--name-only", next.as_str()]);
    assert_eq!(changed, "new.rs");
}

#[tokio::test]
async fn repos_with_longer_ids_work_too() {
    let init = ["init", "--quiet", "--initial-branch=main"];
    let init = [&init[..], &["--object-format=sha256"]].concat();
    let story = Story::in_world(World::with_repo(&init).await).await;
    let gpg = "cat > /dev/null; echo '-----BEGIN PGP SIGNATURE-----'";
    let gpg = story.world.script("bin/gpg", gpg).display().to_string();
    story.write("total.rs", "ours\n");
    let ours = story.commit(&story.start).await;
    let main = story.main_moves(&[("total.rs", "theirs\n")], &[]).await;
    let settings = format!("[commit]\ngpgSign = true\n[gpg]\nprogram = {gpg}");
    story.world.append("home/settings", &settings);
    conflict(story.merge(&ours, &main).await);
    story.write("total.rs", "ours\ntheirs\n");

    let committed = story.finish(&ours, &main).await.expect("finish");

    let commit = committed.commit.expect("a commit");
    assert_eq!(commit.as_str().len(), 64);
    let text = story.git(&["cat-file", "commit", commit.as_str()]);
    assert!(text.contains("\ngpgsig-sha256 -----BEGIN"), "{text}");
}

/// Older ones know `merge-tree` too, but as something else.
#[tokio::test]
async fn a_git_that_cannot_merge_like_this_is_named() {
    let mut story = Story::new().await;
    let path = story.with_git(
        "case \" $* \" in *\" merge-tree \"*)\n\
         echo 'usage: git merge-tree <base-tree> <branch1> <branch2>' >&2; exit 129;; esac",
    );
    let more = [("PATH", path.as_os_str())];
    story.world.link_with(&more, Times::default()).await;
    let main = story.main_moves(&[("new.rs", "new\n")], &[]).await;

    let merged = story.merge(&story.start, &main).await;

    assert_eq!(merged, refused(Refused::GitTooOld));
    assert_eq!(story.status(), "");
}
