//! What a look finds, and what it makes of it.

use super::*;

#[tokio::test(start_paused = true)]
async fn a_lost_open_finds_the_pr() {
    let (stage, ids) = Stage::with(Plan::default(), settings(), 1).await;
    stage.until_step(ids[0], Step::Open).await;
    stage.world.truth().plan.loses_answer = true;

    stage.until_phase(ids[0], Phase::Clean).await;

    let truth = stage.world.truth();
    assert!(!truth.plan.loses_answer, "no answer was lost");
    assert_eq!(truth.prs.len(), 1);
    assert_eq!(stage.work(ids[0]).pr.as_ref(), Some(&truth.prs[0].id));
}

#[tokio::test(start_paused = true)]
async fn a_lost_request_for_a_review_is_not_sent_twice() {
    let (stage, ids) = Stage::with(Plan::default(), settings(), 1).await;
    stage.until_step(ids[0], Step::AskCopilot).await;
    stage.world.truth().plan.loses_answer = true;

    stage.until_phase(ids[0], Phase::Clean).await;

    let deeds = stage.world.truth().deeds.clone();
    let asked = deeds.iter().filter(|deed| *deed == "AskCopilot").count();
    assert_eq!(asked, 1, "{deeds:?}");
}

/// GitHub takes a moment to show a request, but it knows when it came.
#[tokio::test(start_paused = true)]
async fn a_lost_request_is_also_found_by_its_time() {
    let plan = Plan {
        hides_reviewers: true,
        ..Plan::default()
    };
    let (stage, ids) = Stage::with(plan, settings(), 1).await;
    stage.until_step(ids[0], Step::AskCopilot).await;
    stage.world.truth().plan.loses_answer = true;

    stage.until_phase(ids[0], Phase::Clean).await;

    let deeds = stage.world.truth().deeds.clone();
    let asked = deeds.iter().filter(|deed| *deed == "AskCopilot").count();
    assert_eq!(asked, 1, "{deeds:?}");
}

/// Else they would only get more, and each can have gigabytes.
#[tokio::test(start_paused = true)]
async fn an_agent_gives_its_place_back_however_it_ends() {
    let plan = Plan {
        loses_conversation: true,
        needs_fix: true,
        ..Plan::default()
    };
    let (stage, ids) = Stage::with(plan, settings(), 1).await;
    stage.until_step(ids[0], Step::Build).await;
    sleep(SHORT * 5).await;
    assert_eq!(stage.world.truth().places, 1);
    stage.wish(ids[0], Wish::Pause).await;
    sleep(LONG).await;
    assert_eq!(stage.world.truth().places, 0, "after a stop");

    stage.wish(ids[0], Wish::Go).await;
    stage.until_phase(ids[0], Phase::Clean).await;
    assert_eq!(stage.world.truth().places, 0);
}

/// A second request would only cost more.
#[tokio::test(start_paused = true)]
async fn copilot_is_not_asked_if_it_reviews_by_itself() {
    let plan = Plan {
        has_review_rule: true,
        ..Plan::default()
    };
    let (stage, ids) = Stage::with(plan, settings(), 1).await;

    stage.until_phase(ids[0], Phase::Clean).await;

    let deeds = stage.world.truth().deeds.clone();
    assert!(!deeds.contains(&"AskCopilot".into()), "{deeds:?}");
}

/// The answers fail quickly then, but that says nothing about the work.
#[tokio::test(start_paused = true)]
async fn without_a_connection_a_work_waits_and_goes_on_by_itself() {
    let (stage, ids) = Stage::with(Plan::default(), settings(), 1).await;
    stage.until_phase(ids[0], Phase::Doing(Step::Open)).await;
    stage.world.truth().plan.is_offline = true;
    sleep(Duration::from_secs(40 * 60)).await;

    let work = stage.work(ids[0]);
    assert_eq!((work.hold, work.counts.failed), (None, 0));
    assert_eq!(work.phase, Phase::Doing(Step::Open));
    assert_eq!(stage.world.truth().prs, []);

    stage.world.truth().plan.is_offline = false;
    stage.until_phase(ids[0], Phase::Clean).await;
}

/// The login is checked before a push, and that needs a connection too.
#[tokio::test(start_paused = true)]
async fn a_push_without_a_connection_waits_for_one() {
    let (stage, ids) = Stage::with(Plan::default(), settings(), 1).await;
    stage.until_step(ids[0], Step::Push).await;
    stage.world.truth().plan.is_offline = true;
    sleep(Duration::from_secs(40 * 60)).await;

    let work = stage.work(ids[0]);
    assert_eq!((work.phase, work.hold), (Phase::Doing(Step::Push), None));
    assert_eq!(stage.world.truth().remote.len(), 0);

    stage.world.truth().plan.is_offline = false;
    stage.until_phase(ids[0], Phase::Clean).await;
}

/// Too many requests at once, or no way to GitHub for a moment.
#[tokio::test(start_paused = true)]
async fn one_look_that_fails_needs_nobody() {
    let text = || "Try again later.".to_string();
    for error in [PortError::NotSent(text()), PortError::Refused(text())] {
        let (stage, ids) = Stage::with(Plan::default(), settings(), 1).await;
        stage.until_phase(ids[0], Phase::Doing(Step::Open)).await;
        stage.world.truth().plan.bad_look = Some(error.clone());

        sleep(Duration::from_secs(8 * 60 * 60)).await;

        assert_eq!(stage.world.truth().plan.bad_look, None, "nobody looked");
        let work = stage.work(ids[0]);
        assert_eq!((work.phase, work.hold), (Phase::Clean, None), "{error:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_long_time_without_a_connection_is_a_question() {
    let (stage, ids) = Stage::with(Plan::default(), settings(), 1).await;
    stage.until_phase(ids[0], Phase::Doing(Step::Open)).await;
    stage.world.truth().plan.is_offline = true;

    let hold = stage.until_held(ids[0]).await;

    let expected = Need::WaitedTooLong(Why::StepUnclear);
    assert_eq!(hold, Hold::Needs(expected));
}

/// The user can have opened it, or an engine that is gone.
#[tokio::test(start_paused = true)]
async fn an_open_pr_of_the_branch_is_taken() {
    let (stage, ids) = Stage::with(Plan::default(), settings(), 1).await;
    let id = PrId {
        repo: "shop/pay".into(),
        number: 9,
    };
    let body = "I began by hand.".to_string();
    stage.world.truth().prs.push(FakePr {
        by: ME.into(),
        id: id.clone(),
        branch: "feat/pay-1".into(),
        title: "My own".into(),
        body: body.clone(),
        state: State::Open,
        part: None,
        asked: Vec::new(),
        is_edited: false,
    });

    stage.until_phase(ids[0], Phase::Clean).await;

    assert_eq!(stage.work(ids[0]).pr, Some(id));
    let truth = stage.world.truth();
    assert_eq!(truth.prs.len(), 1);
    let pr = &truth.prs[0];
    assert_eq!((&*pr.title, &pr.body), ("My own", &body));
    assert!(pr.part.is_some(), "cruisectl adds its own part");
}

/// Somebody closed it before we could see it, and the clock of GitHub can be behind ours.
#[tokio::test(start_paused = true)]
async fn a_closed_pr_of_the_branch_is_a_question() {
    let (stage, ids) = Stage::with(Plan::default(), settings(), 1).await;
    let closed = stage.world.time() - SignedDuration::from_mins(4);
    let id = PrId {
        repo: "shop/pay".into(),
        number: 9,
    };
    stage.world.truth().prs.push(FakePr {
        id: id.clone(),
        by: ME.into(),
        branch: "feat/pay-1".into(),
        title: "My own".into(),
        body: String::new(),
        state: State::Closed(closed),
        part: None,
        asked: Vec::new(),
        is_edited: false,
    });

    let hold = stage.until_held(ids[0]).await;

    assert_eq!(hold, Hold::Needs(Need::PrClosed(id)));
    let truth = stage.world.truth();
    assert_eq!(truth.prs.len(), 1);
    assert_eq!(truth.deeds, ["push start+form"], "nothing on a closed one");
}

#[tokio::test(start_paused = true)]
async fn a_pr_that_was_closed_before_the_work_is_not_about_it() {
    let (stage, ids) = Stage::with(Plan::default(), settings(), 1).await;
    let closed = stage.world.time() - SignedDuration::from_mins(6);
    stage.world.truth().prs.push(FakePr {
        by: ME.into(),
        id: PrId {
            repo: "shop/pay".into(),
            number: 9,
        },
        branch: "feat/pay-1".into(),
        title: "An earlier try".into(),
        body: String::new(),
        state: State::Closed(closed),
        part: None,
        asked: Vec::new(),
        is_edited: false,
    });

    stage.until_phase(ids[0], Phase::Clean).await;

    assert_eq!(stage.world.truth().prs.len(), 2);
}

#[tokio::test(start_paused = true)]
async fn a_commit_of_somebody_else_is_a_question() {
    let (stage, ids) = Stage::with(Plan::default(), settings(), 1).await;
    let foreign = Commit {
        sha: Sha("theirs".into()),
        parents: Vec::new(),
        files: "theirs".into(),
    };
    let branch = "feat/pay-1".to_string();
    let mut remote = BTreeMap::from([(branch, foreign)]);
    std::mem::swap(&mut stage.world.truth().remote, &mut remote);

    let hold = stage.until_held(ids[0]).await;

    assert_eq!(hold, Hold::Needs(Need::ForeignCommit));
    let truth = stage.world.truth();
    assert_eq!(truth.remote["feat/pay-1"].files, "theirs");
    assert_eq!(truth.deeds, Vec::<String>::new());
}

/// A program of the last engine could still change the files.
#[tokio::test(start_paused = true)]
async fn nothing_begins_while_an_old_program_may_run() {
    let (mut stage, ids) = Stage::with(Plan::default(), settings(), 1).await;
    stage.until_step(ids[0], Step::Build).await;
    stage.world.truth().plan.is_loud = true;
    let runs = stage.world.truth().runs.len();

    stage.restart().await;
    sleep(Duration::from_secs(20 * 60)).await;

    let work = stage.work(ids[0]);
    assert_eq!(work.wait.map(|wait| wait.why), Some(Why::StepUnclear));
    assert_eq!(stage.world.truth().runs.len(), runs);

    stage.world.truth().plan.is_loud = false;
    stage.until_phase(ids[0], Phase::Clean).await;
}

#[tokio::test(start_paused = true)]
async fn a_merged_pr_ends_the_work_by_itself() {
    let (stage, ids) = Stage::with(Plan::default(), settings(), 1).await;
    stage.until_phase(ids[0], Phase::Clean).await;
    stage.wish(ids[0], Wish::Sent).await;
    assert_eq!(stage.work(ids[0]).phase, Phase::WithTeam);

    stage.world.truth().prs[0].state = State::Merged(fixtures::at(1));

    stage.until_phase(ids[0], Phase::Merged).await;
}

/// The end of the wait is known, so nobody has to do anything.
#[tokio::test(start_paused = true)]
async fn a_usage_limit_passes_by_itself() {
    let plan = Plan {
        has_usage_limit: true,
        ..Plan::default()
    };
    let (stage, ids) = Stage::with(plan, settings(), 1).await;
    let is_limited = |state: &WorkState| {
        let wait = state.saved.work.wait;
        wait.is_some_and(|wait| wait.why == Why::UsageLimit)
    };
    stage.until(ids[0], "limited", is_limited).await;

    stage.until_phase(ids[0], Phase::Clean).await;
}

/// Each read may take longer than the time until the next one is due.
#[tokio::test(start_paused = true)]
async fn slow_answers_of_github_come_to_their_end() {
    let plan = Plan {
        facts_take: Some(Duration::from_secs(70)),
        ..Plan::default()
    };
    let (stage, ids) = Stage::with(plan, settings(), 1).await;

    stage.until_phase(ids[0], Phase::Clean).await;
}

/// GitHub deletes the branch then, and nobody looks at what is pushed after that.
#[tokio::test(start_paused = true)]
async fn a_merge_during_a_fix_is_a_question_before_the_push() {
    let plan = Plan {
        needs_fix: true,
        ..Plan::default()
    };
    let (stage, ids) = Stage::with(plan, settings(), 1).await;
    stage.until_step(ids[0], Step::Fix).await;
    let id = {
        let mut truth = stage.world.truth();
        truth.prs[0].state = State::Merged(fixtures::at(1));
        truth.remote.clear();
        truth.deeds.clear();
        truth.prs[0].id.clone()
    };

    let hold = stage.until_held(ids[0]).await;

    assert_eq!(hold, Hold::Needs(Need::PrClosed(id)));
    let truth = stage.world.truth();
    assert_eq!(truth.deeds, Vec::<String>::new());
    assert!(truth.remote.is_empty(), "the branch is there again");
}

#[tokio::test(start_paused = true)]
async fn a_branch_that_is_gone_is_not_pushed_again() {
    let plan = Plan {
        needs_fix: true,
        ..Plan::default()
    };
    let (stage, ids) = Stage::with(plan, settings(), 1).await;
    stage.until_step(ids[0], Step::Fix).await;
    stage.world.truth().remote.clear();

    let hold = stage.until_held(ids[0]).await;

    let expected = Need::WaitedTooLong(Why::StepUnclear);
    assert_eq!(hold, Hold::Needs(expected));
    assert!(stage.world.truth().remote.is_empty());
}

/// A pull request that can't be read may be closed.
#[tokio::test(start_paused = true)]
async fn a_pr_that_nobody_can_read_is_not_taken_for_open() {
    let (stage, ids) = Stage::with(Plan::default(), settings(), 1).await;
    stage.until_step(ids[0], Step::Open).await;
    stage.world.truth().plan.loses_answer = true;
    stage.world.truth().plan.hides_prs = true;

    let hold = stage.until_held(ids[0]).await;

    let expected = Need::WaitedTooLong(Why::StepUnclear);
    assert_eq!(hold, Hold::Needs(expected));
    assert_eq!(stage.work(ids[0]).phase, Phase::Doing(Step::Open));
}

/// It was opened, and only what became of it couldn't be read.
#[tokio::test(start_paused = true)]
async fn one_failed_look_at_the_pr_needs_nobody() {
    let (stage, ids) = Stage::with(Plan::default(), settings(), 1).await;
    stage.until_step(ids[0], Step::Open).await;
    {
        let mut truth = stage.world.truth();
        truth.plan.loses_answer = true;
        truth.plan.bad_read = Some(PortError::Refused("Try again later.".into()));
    }

    stage.until_phase(ids[0], Phase::Clean).await;

    let truth = stage.world.truth();
    assert_eq!(truth.plan.bad_read, None, "nobody looked");
    assert_eq!(truth.prs.len(), 1);
}

/// The engine is killed during this step, and then this commit is the newest.
async fn after_a_foreign_commit(
    plan: Plan,
    step: Step,
    commit: impl FnOnce(&world::Folder) -> Commit,
) -> Work {
    let (mut stage, ids) = Stage::with(plan, settings(), 1).await;
    stage.until_step(ids[0], step).await;
    stage.kill();
    {
        let mut truth = stage.world.truth();
        let folder = truth.folders.get_mut("feat/pay-1").expect("a folder");
        let commit = commit(folder);
        folder.commits.push(commit);
    }
    stage.start().await;
    stage.until_held(ids[0]).await;
    stage.work(ids[0])
}

fn newest(folder: &world::Folder) -> Sha {
    folder.commits.last().expect("a commit").sha.clone()
}

fn assert_unclear(work: &Work) {
    let expected = Need::WaitedTooLong(Why::StepUnclear);
    assert_eq!(work.hold, Some(Hold::Needs(expected)));
    assert_ne!(work.head, Some(Sha("theirs".into())), "it isn't ours");
}

/// Nobody has tested them.
#[tokio::test(start_paused = true)]
async fn a_commit_with_other_files_is_not_ours() {
    let work = after_a_foreign_commit(Plan::default(), Step::Commit, |folder| Commit {
        sha: Sha("theirs".into()),
        parents: vec![newest(folder)],
        files: "other".into(),
    });
    assert_unclear(&work.await);
}

#[tokio::test(start_paused = true)]
async fn a_commit_on_another_one_is_not_ours() {
    let work = after_a_foreign_commit(Plan::default(), Step::Commit, |folder| Commit {
        sha: Sha("theirs".into()),
        parents: vec![Sha("another".into())],
        files: folder.files.clone(),
    });
    assert_unclear(&work.await);
}

#[tokio::test(start_paused = true)]
async fn a_commit_with_one_parent_is_no_merge() {
    let plan = Plan {
        has_moved_main: true,
        merges_cleanly: true,
        ..Plan::default()
    };
    let work = after_a_foreign_commit(plan, Step::MergeMain, |folder| Commit {
        sha: Sha("theirs".into()),
        parents: vec![newest(folder)],
        files: folder.files.clone(),
    });
    assert_unclear(&work.await);
}

/// The engine has died while it wrote a conflict, and the user has solved it by hand.
#[tokio::test(start_paused = true)]
async fn a_merge_that_the_user_has_made_is_not_undone() {
    let plan = Plan {
        has_moved_main: true,
        ..Plan::default()
    };
    let (mut stage, ids) = Stage::with(plan, settings(), 1).await;
    stage.until_step(ids[0], Step::MergeMain).await;
    stage.kill();
    let theirs = {
        let mut truth = stage.world.truth();
        let folder = truth.folders.get_mut("feat/pay-1").expect("a folder");
        folder.half_merge = Some(folder.files.clone());
        folder.files = "solved by the user".into();
        let commit = Commit {
            sha: Sha("theirs".into()),
            parents: vec![newest(folder), Sha("main".into())],
            files: folder.files.clone(),
        };
        folder.commits.push(commit.clone());
        commit
    };

    stage.start().await;
    stage.until_held(ids[0]).await;

    assert_unclear(&stage.work(ids[0]));
    let truth = stage.world.truth();
    let folder = &truth.folders["feat/pay-1"];
    assert_eq!(folder.files, "solved by the user");
    assert_eq!(folder.commits.last(), Some(&theirs));
}

/// It may be a disk that is gone for a while, so there is time first.
#[tokio::test(start_paused = true)]
async fn a_look_that_can_not_be_made_asks_later_and_says_why() {
    let (mut stage, ids) = Stage::with(Plan::default(), settings(), 1).await;
    stage.until_step(ids[0], Step::Commit).await;
    stage.world.truth().plan.has_no_commits = true;
    stage.restart().await;
    let began = Instant::now();

    let hold = stage.until_held(ids[0]).await;

    let text = hold.to_string();
    assert!(text.contains("there is no folder"), "{text}");
    assert!(began.elapsed() > Duration::from_secs(50 * 60));

    stage.world.truth().plan.has_no_commits = false;
    stage.wish(ids[0], Wish::Go).await;
    stage.until_phase(ids[0], Phase::Clean).await;
}

#[tokio::test(start_paused = true)]
async fn a_push_that_keeps_failing_is_asked_about_with_its_reason() {
    let plan = Plan {
        refused_pushes: 3,
        ..Plan::default()
    };
    let (stage, ids) = Stage::with(plan, settings(), 1).await;

    let hold = stage.until_held(ids[0]).await;

    let text = hold.to_string();
    assert!(text.contains("a hook of the repo said no"), "{text}");
    stage.wish(ids[0], Wish::Go).await;
    stage.until_phase(ids[0], Phase::Clean).await;
}
