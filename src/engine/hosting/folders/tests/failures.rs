//! What the user hears, and whether a step is tried again by itself.

use super::*;
use crate::domain::work::{Need, Step};
use crate::git::{Commit, DroppedBranch, GitError, LostCommit, Refused};

fn commit() -> Commit {
    Commit::parse(&"a".repeat(40)).expect("a commit")
}

#[tokio::test]
async fn a_repo_on_a_disk_that_is_away_is_tried_again() {
    let site = Site::new().await;
    site.make().await;
    fs::rename(site.world.path("repo"), site.world.path("away")).expect("rename");
    let failure = site.folders.tree(&place()).await.expect_err("no");
    let folder = site.world.path("repo").display().to_string();
    let text = format!(
        "The folder {folder} of shop/pay is missing. Connect its disk, or correct the path in \
         your settings"
    );
    assert_eq!((failure.why, failure.again), (text, true));
}

/// Such an entry doesn't say which repo it is.
#[tokio::test]
async fn a_repo_without_a_name_can_be_away_too() {
    let site = Site::new().await;
    site.make().await;
    site.write_settings("[[repos]]\npath = \"/away/pay\"\n".into());
    let failure = site.folders.tree(&place()).await.expect_err("no");
    let text = "Your settings have no repo shop/pay any more, or its folder is missing. Bring it \
         back, or drop this work";
    assert_eq!((&*failure.why, failure.again), (text, false));
}

/// Nobody can start anew in the middle of a work.
#[tokio::test]
async fn a_commit_that_was_amended_is_a_question_with_a_way_out() {
    let site = Site::new().await;
    let base = site.make().await;
    site.write("new.rs", "new\n").await;
    let head = site.commit(&base).await;
    let folder = site.folder().await;
    let words = ["commit", "--quiet", "--amend", "-m", "better words"];
    site.world.git_in(&folder, &words);
    let tree = site.folders.tree(&place()).await.expect("tree");
    let committed = site.folders.commit(&place(), &head, &tree, "Round").await;
    let failure = committed.expect_err("a question");
    let text = format!(
        "The branch was rewritten: the commit {} is no longer part of it. Put it back, or drop \
         this work",
        head.0
    );
    assert_eq!((failure.why, failure.again), (text, false));
}

/// The next try undoes the merge by itself, which the user can't do here.
#[test]
fn a_merge_that_was_cut_short_is_judged_by_what_went_wrong() {
    let unfinished = |inner| failed(Refused::Unfinished(Box::new(inner)).into());
    let full = GitError::File {
        path: "total.rs".into(),
        why: "no storage space".into(),
    };
    let failure = unfinished(full);
    let text = "Only a part of the files could be written. Could not use total.rs: no storage \
         space";
    assert_eq!((&*failure.why, failure.again), (text, true));

    let failure = unfinished(GitError::OtherHead);
    assert!(!failure.again, "{failure:?}");
    assert!(!failure.why.contains("undo"), "{failure:?}");

    let failure = failed(Refused::MergeCutOff.into());
    let text = "The merge of the main branch was cut off";
    assert_eq!((&*failure.why, failure.again), (text, true));
}

#[test]
fn what_says_try_again_is_tried_again() {
    let failure = failed(GitError::TookTooLong(BRANCH.into()));
    assert!(failure.again, "{failure:?}");
}

/// Another try would find nothing any more, and nobody would hear of it.
#[test]
fn a_stash_of_an_agent_is_a_question() {
    let (folder, old) = ("/work/pay".into(), "/my data/it's/old/pay".into());
    let failure = failed(GitError::Stash { folder, old });
    let text = r#"The agent may have left work in a Git stash. Go on without it, or get it first: in /work/pay, run "git fetch '/my data/it'\''s/old/pay' refs/stash" and then "git stash apply FETCH_HEAD". Run nothing in the folder that the first one names, because the agent could write its settings"#;
    assert_eq!((&*failure.why, failure.again), (text, false));

    // The question has only its start, which has to be enough.
    let (step, why) = (Step::Build, failure.why);
    let question = Need::StepFailed { step, why }.to_string();
    assert!(question.contains("Go on without it, or get it first: in"));
    assert!(!question.contains("git fetch"), "{question}");
}

/// Nobody can say yes to it here.
#[test]
fn a_push_that_brings_commits_back_says_how_to_do_it() {
    let lost = LostCommit {
        id: commit(),
        title: "Round".into(),
        date: None,
        is_amended: false,
    };
    let branch = DroppedBranch {
        name: "other".into(),
        commits: vec![lost],
    };
    let failure = failed(GitError::Deleted(vec![branch]));
    let text = "1 commit comes from other, which the remote may have deleted or set back. A push \
         would bring that back. Push it yourself if you want that, then go on";
    assert_eq!((&*failure.why, failure.again), (text, false));
}

/// An agent can repair a loop without an end, but not a full disk.
#[test]
fn only_a_full_disk_is_no_failure_of_the_tests() {
    let has_passed = |how, code| {
        let end = TestEnd {
            how,
            code,
            output: "2 passed".into(),
            passed: vec!["pays".into()],
            is_memory_open: false,
            blocked: Vec::new(),
        };
        let cut = result_of(Tree("abc".into()), "just test", end)?;
        Ok::<_, Failure>(match cut {
            Cut::Stopped => None,
            Cut::Done(tested) => {
                assert_eq!(tested.tree, Tree("abc".into()));
                Some(tested.is_fine())
            }
        })
    };
    assert_eq!(has_passed(TestStop::Ended, Some(0)), Ok(Some(true)));
    assert_eq!(has_passed(TestStop::Ended, Some(1)), Ok(Some(false)));
    assert_eq!(has_passed(TestStop::Ended, None), Ok(Some(false)));
    assert_eq!(has_passed(TestStop::TimeUp, None), Ok(Some(false)));
    assert_eq!(has_passed(TestStop::Stopped, None), Ok(None));
    let failure = has_passed(TestStop::DiskFull, None).expect_err("no result");
    assert!(failure.again, "{failure:?}");
}

/// The login of Git can lack a right that the one of cruisectl has.
#[test]
fn a_workflow_that_git_may_not_push_is_a_question_with_a_way_out() {
    let note = "[remote rejected] (refusing to allow an OAuth App to create or update workflow \
        `.github/workflows/ci.yml` without `workflow` scope)";
    let failure = failed(GitError::Rejected(note.into()));
    assert!(
        failure.why.contains("gh auth refresh -s workflow"),
        "{failure:?}"
    );
    assert!(!failure.again);

    let other = failed(GitError::Rejected("[rejected] (fetch first)".into()));
    assert!(other.again && !other.why.contains("workflow"), "{other:?}");
}
