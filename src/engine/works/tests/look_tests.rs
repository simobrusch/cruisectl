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
    stage.until_step(ids[0], Step::Push).await;
    stage.world.truth().plan.is_offline = true;
    sleep(Duration::from_secs(40 * 60)).await;

    let work = stage.work(ids[0]);
    assert_eq!((work.hold, work.counts.failed), (None, 0));
    assert_eq!(work.phase, Phase::Doing(Step::Open));
    assert_eq!(stage.world.truth().prs, []);

    stage.world.truth().plan.is_offline = false;
    stage.until_phase(ids[0], Phase::Clean).await;
}

#[tokio::test(start_paused = true)]
async fn a_long_time_without_a_connection_is_a_question() {
    let (stage, ids) = Stage::with(Plan::default(), settings(), 1).await;
    stage.until_step(ids[0], Step::Push).await;
    stage.world.truth().plan.is_offline = true;

    let hold = stage.until_held(ids[0]).await;

    let expected = Need::WaitedTooLong(Why::StepUnclear);
    assert_eq!(hold, Hold::Needs(expected));
}

/// Whether somebody closed it before we could see it.
#[tokio::test(start_paused = true)]
async fn a_closed_pr_of_the_branch_is_a_question() {
    let (stage, ids) = Stage::with(Plan::default(), settings(), 1).await;
    let id = PrId {
        repo: "shop/pay".into(),
        number: 9,
    };
    stage.world.truth().prs.push(FakePr {
        id: id.clone(),
        branch: "feat/pay-1".into(),
        title: "An earlier try".into(),
        state: State::Closed(fixtures::at(1)),
        part: None,
        asked: Vec::new(),
    });

    let hold = stage.until_held(ids[0]).await;

    assert_eq!(hold, Hold::Needs(Need::PrClosed(id)));
    assert_eq!(stage.world.truth().prs.len(), 1);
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
