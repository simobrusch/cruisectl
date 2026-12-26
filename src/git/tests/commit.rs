//! All files of a work folder become one commit of the user.

use std::ffi::OsStr;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::symlink;
use std::path::PathBuf;

use super::story::{Story, WHO, has_marks};
use super::traps::{SETTINGS, Trapped};
use super::world::has_sandbox;
use crate::git::{AgreedFiles, Commit, GitError, Refused};

fn refused<T>(why: Refused) -> Result<T, GitError> {
    Err(GitError::Refused(why))
}

#[tokio::test]
async fn all_files_become_one_commit_of_the_user() {
    let story = Story::new().await;
    story.write("total.rs", "changed\n");
    story.write("deep/er/new.rs", "new\n");
    fs::remove_file(story.path("src/tax.rs")).expect("delete");

    let committed = story.try_commit(&story.start).await.expect("commit");

    let commit = committed.commit.expect("a commit");
    assert_eq!(story.head(), commit);
    assert_eq!(story.parents(&commit), std::slice::from_ref(&story.start));
    let files = [".gitignore", "deep/er/new.rs", "total.rs"];
    assert_eq!(story.files_in(commit.as_str()), files);
    assert_eq!(story.status(), "", "the index is that of the commit");
    let who = story.git(&["show", "-s", "--format=%an <%ae>%n%cn <%ce>%n%B"]);
    assert_eq!(who, format!("{WHO}\n{WHO}\nwork"));
    assert!(!committed.lacks_signature);
    assert_eq!(committed.left_out, [] as [PathBuf; 0]);
    assert_eq!(story.world.push(&story.folder).await, Ok(commit));
}

#[tokio::test]
async fn without_a_change_there_is_no_commit() {
    let story = Story::new().await;
    story.write("run.log", "ignored\n");

    let committed = story.try_commit(&story.start).await.expect("commit");

    assert_eq!(committed.commit, None);
    assert_eq!(committed.tree, story.tree_of(&story.start));
    assert_eq!(story.head(), story.start);
}

/// As after a crash between the commit and the note of it.
#[tokio::test]
async fn a_commit_that_is_there_already_is_told() {
    let story = Story::new().await;
    story.write("new.rs", "new\n");
    let commit = story.commit(&story.start).await;

    let again = story.try_commit(&story.start).await.expect("commit");

    assert_eq!(again.commit, Some(commit.clone()));
    assert_eq!(story.head(), commit);
    let none = story.try_commit(&commit).await.expect("commit");
    assert_eq!(none.commit, None);
}

#[tokio::test]
async fn a_commit_by_the_agent_is_kept() {
    let story = Story::new().await;
    if !has_sandbox(&story.world.git) {
        return;
    }
    let agent = story.world.prepare(&story.folder).await;
    let theirs = story.world.agent_work(&agent, "round.rs");

    let alone = story.try_commit(&story.start).await.expect("commit");
    assert_eq!(alone.commit, Some(theirs.clone()), "nothing to add");

    story.write("more.rs", "more\n");
    let commit = story.commit(&theirs).await;
    assert_eq!(story.parents(&commit), [theirs]);
    let files = story.files_in(commit.as_str());
    assert!(files.contains(&"round.rs".into()) && files.contains(&"more.rs".into()));
    assert_eq!(story.status(), "");
}

#[tokio::test]
async fn a_history_that_was_rewritten_is_refused() {
    let story = Story::new().await;
    story.write("new.rs", "new\n");
    let known = story.commit(&story.start).await;
    story.git(&["commit", "--quiet", "--amend", "-m", "another"]);
    let head = story.head();
    story.write("more.rs", "more\n");

    let committed = story.try_commit(&known).await;

    assert_eq!(committed, refused(Refused::Rewritten(known.clone())));
    assert_eq!(story.head(), head);
    assert_eq!(story.status(), "?? more.rs");

    if !has_sandbox(&story.world.git) {
        return;
    }
    // Now the agent does it.
    fs::remove_file(story.path("more.rs")).expect("delete");
    let agent = story.world.prepare(&story.folder).await;
    let ask = |words: &[&str]| story.world.agent_git(&agent, words);
    ask(&["commit", "--quiet", "--amend", "-m", "a third"]);

    let committed = story.try_commit(&head).await;

    assert_eq!(committed, refused(Refused::Rewritten(head.clone())));
    assert_eq!(story.head(), head);
}

/// The user has staged one version, and there is another one in the folder.
#[tokio::test]
async fn what_the_user_staged_is_not_lost() {
    let story = Story::new().await;
    story.write("total.rs", "staged\n");
    story.git(&["add", "total.rs"]);
    story.write("total.rs", "later\n");

    let committed = story.try_commit(&story.start).await;

    assert_eq!(committed, Err(GitError::Staged(vec!["total.rs".into()])));
    assert_eq!(story.git(&["show", ":total.rs"]), "staged");
    assert_eq!(story.head(), story.start);

    // The same version is in the commit anyway.
    story.write("new.rs", "new\n");
    story.git(&["add", "--all"]);
    story.commit(&story.start).await;
    assert_eq!(story.status(), "");
}

#[tokio::test]
async fn nothing_is_committed_while_something_else_is_going_on() {
    let story = Story::new().await;
    story.write("new.rs", "new\n");
    story.git(&["checkout", "--quiet", "-b", "side"]);
    let other = story.try_commit(&story.start).await;
    assert_eq!(other, Err(GitError::OtherHead));

    story.git(&["checkout", "--quiet", super::world::BRANCH]);
    let main = story.start.as_str();
    fs::write(story.path(".git/MERGE_HEAD"), format!("{main}\n")).expect("write");
    let merging = story.try_commit(&story.start).await;
    assert!(matches!(merging, Err(GitError::Busy(_))), "{merging:?}");
    assert_eq!(story.head(), story.start);
}

/// `git add` would make a submodule of a repo, and obey it from then on.
#[tokio::test]
async fn a_repo_of_the_agent_never_becomes_a_submodule() {
    let story = Story::new().await;
    for name in ["plain", "back", "total.rs"] {
        let _ = fs::remove_file(story.path(name));
        story.git(&["init", "--quiet", name]);
        let empty = ["commit", "--quiet", "--allow-empty", "-m", "x"];
        story.world.git_in(story.path(name), &empty);
    }
    story.write("plain/code.rs", "x\n");
    story.write(".gitignore", "target\n*.log\n!/back/\n");

    let committed = story.try_commit(&story.start).await.expect("commit");

    let list = story.git(&["ls-tree", "-r", "HEAD"]);
    assert!(!list.contains("160000"), "{list}");
    assert_eq!(story.files_in("HEAD"), [".gitignore", "src/tax.rs"]);
    assert!(committed.left_out.contains(&"back/".into()));
    assert!(story.path("plain/code.rs").exists());
}

#[tokio::test]
async fn hostile_names_and_links_do_no_harm() {
    let story = Story::new().await;
    story.world.write("outside/tax.rs", "not of the repo\n");
    fs::remove_dir_all(story.path("src")).expect("delete");
    symlink(story.world.path("outside"), story.path("src")).expect("link");
    symlink("/dev/zero", story.path("endless")).expect("link");
    let names = [
        &b"line\nbreak"[..],
        b"-rf",
        b":(top)x",
        b"\xff\xfe",
        b" \"'$(id)",
        b"a\\b",
    ];
    for name in names {
        story.write(OsStr::from_bytes(name), "text\n");
    }

    let commit = story.commit(&story.start).await;

    let list = ["ls-tree", "-r", "-z", commit.as_str()];
    let list = story.world.try_git(story.folder.path(), &list).stdout;
    for name in names {
        let path = [b"\t", name, b"\0"].concat();
        let is_there = list.windows(path.len()).any(|part| part == path);
        assert!(is_there, "{}", name.escape_ascii());
    }
    let list = story.git(&["ls-tree", "HEAD", "src", "endless"]);
    assert_eq!(list.matches("120000").count(), 2, "{list}");
    assert_eq!(story.status(), "");
    let outside = fs::read_to_string(story.world.path("outside/tax.rs"));
    assert_eq!(outside.expect("read"), "not of the repo\n");
}

/// Git can't have a file with such a name, so the user has to hear of it.
#[tokio::test]
async fn a_name_that_git_does_not_take_is_told() {
    let story = Story::new().await;
    story.write("git~1", "x\n");
    story.write("new.rs", "new\n");

    let committed = story.try_commit(&story.start).await.expect("commit");

    assert_eq!(committed.left_out, [PathBuf::from("git~1")]);
    assert!(committed.commit.is_some());
}

#[tokio::test]
async fn a_file_of_a_filter_is_not_committed_in_the_wrong_form() {
    let story = Story::new().await;
    story.write(".gitattributes", "*.psd filter=lfs\n");
    story.write("a.psd", "a whole picture\n");

    let committed = story.try_commit(&story.start).await;

    assert_eq!(committed, Err(GitError::NeedsFilter("a.psd".into())));
    assert_eq!(story.head(), story.start);
}

/// A merge marks what both sides have changed.
const HALF: &str = "a\n<<<<<<< one\nb\n=======\nc\n>>>>>>> two\n";

#[tokio::test]
async fn markers_of_a_conflict_are_never_committed() {
    let story = Story::with_files(&[("docs.md", HALF)]).await;
    story.write("total.rs", HALF);
    story.write("other.rs", HALF.replace('\n', "\r\n"));

    let committed = story.try_commit(&story.start).await;

    has_marks(committed, &["other.rs", "total.rs"]);
    assert_eq!(story.head(), story.start);

    // Those that were there before are none, and neither is a title.
    fs::remove_file(story.path("other.rs")).expect("delete");
    story.write("total.rs", "Title\n=======\n");
    story.write("docs.md", format!("More\n{HALF}"));
    fs::rename(story.path("docs.md"), story.path("moved.md")).expect("move");
    story.write("moved.md", HALF);
    story.commit(&story.start).await;
}

#[tokio::test]
async fn a_commit_needs_a_name_and_a_message() {
    let story = Story::new().await;
    story.write("new.rs", "new\n");
    let folders = &story.world.folders;
    let none = AgreedFiles::default();
    let nothing = folders.commit_all(&story.folder, &story.start, " \n\u{7}", &none);
    assert_eq!(nothing.await, refused(Refused::NoMessage));

    let message = "feat: a title\0\u{1b}[31m\n\n-m text\n# not a comment\n";
    let named = folders.commit_all(&story.folder, &story.start, message, &none);
    named.await.expect("commit");
    let written = story.git(&["show", "-s", "--format=%B"]);
    assert_eq!(written, "feat: a title[31m\n\n-m text\n# not a comment");

    story.world.write("home/settings", "[user]\nname = Robin\n");
    story.write("new.rs", "newer\n");
    let nobody = story.try_commit(&story.head()).await;
    assert_eq!(nobody, refused(Refused::NoName));
}

/// Settings of the clone, and of the user where a repo could name a file.
#[tokio::test]
async fn no_program_runs_for_a_commit_or_a_merge() {
    let trapped = Trapped::new().await;
    let settings = SETTINGS.map(|setting| (setting, trapped.filled(setting)));
    let trap = trapped.trap.clone();
    let marker = trapped.world.path("marker");
    let mut story = Story::in_world(trapped.world).await;
    let start = story.world.save();
    for (setting, filled) in settings {
        story.rewind(&start).await;
        story.write(".gitattributes", "* diff=evil merge=evil\n");
        story.write("total.rs", "ours\n");
        let config = story.path(".git/config");
        let old = fs::read_to_string(&config).expect("read");
        fs::write(&config, format!("{old}\n{filled}\n")).expect("write");
        for hook in super::traps::HOOKS {
            fs::create_dir_all(story.path(".git/hooks")).expect("folder");
            fs::copy(&trap, story.path(".git/hooks").join(hook)).expect("copy");
        }
        let head = Commit::parse(story.start.as_str()).expect("commit");
        let commit = story.try_commit(&head).await.expect(setting);
        let commit = commit.commit.expect(setting);
        assert!(!marker.exists(), "{setting}");
        let main = story.main_moves(&[("total.rs", "theirs\n")], &[]).await;

        story.merge(&commit, &main).await.expect(setting);
        story.undo().await;
        let pairs = story.world.folders.changes(&story.folder, &main, &commit);
        pairs.await.expect(setting);

        assert!(!marker.exists(), "{setting}");
    }
}
