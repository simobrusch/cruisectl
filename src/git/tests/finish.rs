//! A merge of main ends, whoever solved the conflict.

use std::fs;
use std::path::PathBuf;

use super::merge::conflict;
use super::story::{Story, key_file};
use super::world::has_sandbox;
use crate::git::{AgentGit, Commit, Doubt, Doubtful, GitError, Refused};

fn refused<T>(why: Refused) -> Result<T, GitError> {
    Err(GitError::Refused(why))
}

/// Both sides change the same line of `total.rs`. Main also changes, adds and
/// deletes other files.
pub async fn in_conflict() -> (Story, Commit, Commit) {
    let story = Story::with_files(&[("old.rs", "old\n")]).await;
    story.write("total.rs", "ours\n");
    story.write("mine.rs", "mine\n");
    let ours = story.commit(&story.start).await;
    let files = [
        ("total.rs", "theirs\n"),
        ("src/tax.rs", "taxes\n"),
        ("added.rs", "added\n"),
        ("kept.log", "main has it\n"),
        ("deploy.key", "main has this too\n"),
    ];
    let main = story.main_moves(&files, &["old.rs"]).await;
    let merged = story.merge(&ours, &main).await;
    assert_eq!(conflict(merged), [PathBuf::from("total.rs")]);
    (story, ours, main)
}

/// What main has changed there.
pub const ALL_OF_MAIN: [&str; 6] = [
    "added.rs",
    "deploy.key",
    "kept.log",
    "old.rs",
    "src/tax.rs",
    "total.rs",
];

/// The next agent starts in the folder of a half merge, and commits.
#[tokio::test]
async fn an_agent_can_solve_a_conflict() {
    let (story, ours, main) = in_conflict().await;
    if !has_sandbox(&story.world.git) {
        return;
    }
    let agent = story.world.prepare(&story.folder).await;
    story.write("total.rs", "both\n");
    story.world.agent_git(&agent, &["add", "--all"]);
    let commit = ["commit", "--quiet", "-m", "solved"];
    story.world.agent_git(&agent, &commit);
    story.write("more.rs", "more\n");

    let tree = story.tree().await;
    let committed = story.finish(&ours, &main).await.expect("finish");

    assert_eq!(committed.tree, tree);
    let parents = story.parents(&committed.commit.expect("a commit"));
    assert_eq!(parents[1], main);
    assert_eq!(story.parents(&parents[0]), [ours]);
}

#[tokio::test]
async fn markers_that_are_left_stop_the_merge() {
    let (story, ours, main) = in_conflict().await;
    for text in [
        story.read("total.rs").expect("text"),
        format!("both\n>>>>>>> {main}\n"),
        "both\n=======\n".to_string(),
    ] {
        story.write("total.rs", &text);

        let finished = story.finish(&ours, &main).await;

        let files = vec!["total.rs".into()];
        assert_eq!(finished, refused(Refused::Markers(files)), "{text}");
        assert_eq!(story.head(), ours);
        assert_eq!(story.read("total.rs"), Some(text));
    }
}

/// With `git checkout .` or `git stash`, the agent has the old files again. A
/// merge commit with them would take back the work of the colleagues.
#[tokio::test]
async fn what_main_changed_is_not_dropped_in_silence() {
    let (story, ours, main) = in_conflict().await;
    story.git(&["reset", "--hard", "--quiet"]);
    for file in ["added.rs", "deploy.key", "kept.log"] {
        fs::remove_file(story.path(file)).expect("delete");
    }

    let finished = story.finish(&ours, &main).await;

    let files = ALL_OF_MAIN.map(PathBuf::from).to_vec();
    assert_eq!(finished, refused(Refused::Dropped(files.clone())));
    assert_eq!(story.head(), ours);
    let folders = &story.world.folders;
    let agreed = folders
        .finish_merge(&story.folder, &ours, &main, &files)
        .await;
    assert!(agreed.is_ok(), "{agreed:?}");
}

/// There are no marks in such files, so nobody can see that nothing was decided.
#[tokio::test]
async fn a_conflict_without_marks_has_to_be_decided() {
    let story = Story::with_files(&[("gone.rs", "one\n"), ("pic", "\0\u{1}")]).await;
    story.write("gone.rs", "ours\n");
    story.write("pic", "\0\u{2}");
    let ours = story.commit(&story.start).await;
    let main = story.main_moves(&[("pic", "\0\u{3}")], &["gone.rs"]).await;
    let files: Vec<PathBuf> = vec!["gone.rs".into(), "pic".into()];
    assert_eq!(conflict(story.merge(&ours, &main).await), files);

    let undecided = story.finish(&ours, &main).await;
    assert_eq!(undecided, refused(Refused::Dropped(files)));

    fs::remove_file(story.path("gone.rs")).expect("delete");
    let one = story.finish(&ours, &main).await;
    assert_eq!(one, refused(Refused::Dropped(vec!["pic".into()])));
    story.write("pic", "\0\u{3}");
    story.finish(&ours, &main).await.expect("finish");
}

/// The user goes on by hand and merges main, with their own side of the conflict.
#[tokio::test]
async fn a_merge_by_the_user_is_taken_as_it_is() {
    let (story, ours, main) = in_conflict().await;
    story.git(&["stash", "--quiet", "--include-untracked"]);
    let words = [
        "merge",
        "--quiet",
        "-X",
        "ours",
        "-m",
        "by hand",
        main.as_str(),
    ];
    story.git(&words);
    story.git(&["stash", "drop", "--quiet"]);
    let theirs = story.head();

    let asks = story.finish(&ours, &main).await;
    let files = vec!["total.rs".into()];
    assert_eq!(asks, refused(Refused::Dropped(files.clone())));
    let folders = &story.world.folders;
    let committed = folders.finish_merge(&story.folder, &ours, &main, &files);

    assert_eq!(committed.await.expect("finish").commit, Some(theirs));
    assert_eq!(
        story.world.folders.half_merge(&story.folder).await,
        Ok(None)
    );
}

/// The agent makes the merge commit of main itself, with these files.
pub fn agent_merges(story: &Story, agent: &AgentGit, main: &Commit) -> Commit {
    merged_by(|words| story.world.agent_git(agent, words), main)
}

/// Commits all files as a merge of main.
pub fn merged_by(ask: impl Fn(&[&str]) -> String, main: &Commit) -> Commit {
    ask(&["add", "--all"]);
    let tree = ask(&["write-tree"]);
    let head = ask(&["rev-parse", "HEAD"]);
    let words = [
        "commit-tree",
        "-m",
        "merged",
        "-p",
        &head,
        "-p",
        main.as_str(),
    ];
    let commit = ask(&[&words[..], &[&tree]].concat());
    ask(&["reset", "--quiet", "--soft", &commit]);
    Commit::parse(&commit).expect("commit")
}

/// Its merge commit is on the branch before anyone has looked at the files.
#[tokio::test]
async fn marks_in_a_merge_by_the_agent_are_found() {
    let (story, ours, main) = in_conflict().await;
    if !has_sandbox(&story.world.git) {
        return;
    }
    let folders = &story.world.folders;
    let agent = story.world.prepare(&story.folder).await;
    let theirs = agent_merges(&story, &agent, &main);
    // As after a crash right after the commits were taken over.
    story.tree().await;
    assert_eq!(story.head(), theirs);

    let half = folders.half_merge(&story.folder).await.expect("look");
    assert!(half.is_some_and(|half| half.is_over));
    let busy = GitError::Refused(Refused::MergeWaits);
    assert_eq!(story.try_commit(&ours).await, Err(busy.clone()));
    assert_eq!(story.merge(&ours, &main).await, Err(busy));
    for _ in 0..2 {
        let finished = story.finish(&ours, &main).await;
        let marks = Refused::Markers(vec!["total.rs".into()]);
        assert_eq!(finished, refused(marks));
    }

    story.write("total.rs", "both\n");
    let commit = story.finish(&ours, &main).await.expect("finish").commit;
    assert_eq!(story.parents(&commit.expect("a commit")), [theirs]);
    assert_eq!(story.git(&["show", "HEAD:total.rs"]), "both");
    assert_eq!(folders.half_merge(&story.folder).await, Ok(None));
}

#[tokio::test]
async fn a_merge_by_the_agent_does_not_drop_what_main_changed() {
    let (story, ours, main) = in_conflict().await;
    if !has_sandbox(&story.world.git) {
        return;
    }
    let agent = story.world.prepare(&story.folder).await;
    story
        .world
        .agent_git(&agent, &["reset", "--hard", "--quiet"]);
    for file in ["added.rs", "deploy.key", "kept.log"] {
        fs::remove_file(story.path(file)).expect("delete");
    }
    let theirs = agent_merges(&story, &agent, &main);

    let finished = story.finish(&ours, &main).await;

    let files = ALL_OF_MAIN.map(PathBuf::from).to_vec();
    assert_eq!(finished, refused(Refused::Dropped(files.clone())));
    let folders = &story.world.folders;
    let agreed = folders.finish_merge(&story.folder, &ours, &main, &files);
    assert_eq!(agreed.await.expect("finish").commit, Some(theirs));
}

/// If nobody can agree to it, there has to be a way back.
#[tokio::test]
async fn a_merge_by_the_agent_can_be_undone() {
    let (story, ours, main) = in_conflict().await;
    if !has_sandbox(&story.world.git) {
        return;
    }
    let agent = story.world.prepare(&story.folder).await;
    let theirs = agent_merges(&story, &agent, &main);
    let marks = story.finish(&ours, &main).await;
    assert!(marks.is_err(), "{marks:?}");

    let undone = story.undo().await.expect("undone");

    assert_eq!((&undone.to, &story.head()), (&ours, &ours));
    let kept = undone.kept.expect("kept").to_string();
    story.git(&["merge-base", "--is-ancestor", theirs.as_str(), &kept]);
    assert_eq!(story.status(), "");
    assert_eq!(story.read("total.rs").as_deref(), Some("ours\n"));
}

/// Git names the file behind the ID of the commit if the sides call it by
/// different names.
#[tokio::test]
async fn one_mark_in_a_renamed_file_is_found() {
    let lines = |fourth: &str| format!("1\n2\n3\n{fourth}\n5\n6\n7\n8\n");
    let story = Story::with_files(&[("r.rs", &lines("4"))]).await;
    fs::remove_file(story.path("r.rs")).expect("delete");
    story.write("s.rs", lines("ours"));
    let ours = story.commit(&story.start).await;
    let main = story.main_moves(&[("r.rs", &lines("main"))], &[]).await;
    let files = conflict(story.merge(&ours, &main).await);
    assert_eq!(files, [PathBuf::from("s.rs")]);
    for mark in [
        format!(">>>>>>> {main}:r.rs"),
        format!("<<<<<<< {ours}:s.rs"),
    ] {
        assert!(story.read("s.rs").expect("text").contains(&mark), "{mark}");
        let text = lines("both") + &mark + "\n";
        let whole = story.read("s.rs").expect("text");
        story.write("s.rs", text);

        let finished = story.finish(&ours, &main).await;

        assert_eq!(finished, refused(Refused::Markers(vec!["s.rs".into()])));
        story.write("s.rs", whole);
    }
}

#[tokio::test]
async fn doubtful_files_ask_before_a_merge_ends() {
    let (story, ours, main) = in_conflict().await;
    story.write("total.rs", "both\n");
    let size = 5 * 1024 * 1024 + 1;
    story.write("film.bin", vec![1; size]);
    // Main has changed this one too, but not to a key.
    story.write("src/tax.rs", key_file("PRIVATE KEY"));

    let asks = story.finish(&ours, &main).await;

    let doubt = |path: &str, why| Doubt {
        path: path.into(),
        why,
    };
    let doubts = vec![
        doubt("film.bin", Doubtful::Large(size as u64)),
        doubt("src/tax.rs", Doubtful::Private),
    ];
    assert_eq!(asks, refused(Refused::Doubts(doubts)));
    assert_eq!(story.head(), ours);
    let files = ["film.bin", "src/tax.rs"].map(PathBuf::from);
    let folders = &story.world.folders;
    let agreed = folders.finish_merge(&story.folder, &ours, &main, &files);
    agreed.await.expect("finish");
}

#[tokio::test]
async fn a_file_of_a_filter_stops_the_end_of_a_merge() {
    let (story, ours, main) = in_conflict().await;
    story.write("total.rs", "both\n");
    story.write(".gitattributes", "*.psd filter=lfs\n");
    story.write("a.psd", "a whole picture\n");

    let finished = story.finish(&ours, &main).await;

    assert_eq!(finished, Err(GitError::NeedsFilter("a.psd".into())));
    assert_eq!(story.head(), ours);
}

#[tokio::test]
async fn a_commit_without_main_is_no_finished_merge() {
    let story = Story::new().await;
    let main = story.main_moves(&[("new.rs", "new\n")], &[]).await;
    story.write("total.rs", "ours\n");
    story.commit(&story.start).await;

    let finished = story.finish(&story.start, &main).await;

    assert_eq!(finished, refused(Refused::NoMerge));
}

/// `git gc` deletes what nothing names after some weeks.
#[tokio::test]
async fn a_merge_that_waited_for_long_can_still_be_ended() {
    let (story, ours, main) = in_conflict().await;
    let tidy = || story.git(&["gc", "--quiet", "--prune=now"]);
    tidy();
    story.undo().await.expect("undone");
    assert_eq!(story.git(&["for-each-ref", "refs/agent/merge"]), "");
    conflict(story.merge(&ours, &main).await);
    tidy();
    story.write("total.rs", "both\n");
    story.finish(&ours, &main).await.expect("finish");
    assert_eq!(story.git(&["for-each-ref", "refs/agent"]), "");
}

/// The answer that named it can be lost, and it looks like any new file.
#[tokio::test]
async fn a_rescued_file_asks_before_a_merge_ends() {
    let (story, ours, main) = in_conflict().await;
    story.write("total.rs", "both\n");
    story.write("total.rs.cruisectl-1", "late\n");

    let asks = story.finish(&ours, &main).await;

    let doubt = Doubt {
        path: "total.rs.cruisectl-1".into(),
        why: Doubtful::Rescued {
            loses_filter: false,
        },
    };
    assert_eq!(asks, refused(Refused::Doubts(vec![doubt])));
}
