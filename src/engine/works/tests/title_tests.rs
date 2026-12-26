//! A check that refuses the title of the pull request, with the words of real works.

use super::draft_tests::{is_noted, told_by, with_message};
use super::review_tests::{finds_nothing, jobs, office_in};
use super::*;

const TITLE: &str = "PAY-1 Pay by card";
const BETTER: &str = "feat: pay by card (PAY-1)";
const CHECK: TitleCheck = TitleCheck {
    name: "PR title",
    wants: "feat: ",
    is_for_edits: true,
};

fn plan(title_check: TitleCheck) -> Plan {
    Plan {
        title_check: Some(title_check),
        ..with_message(TITLE)
    }
}

fn count(stage: &Stage, deed: &str) -> usize {
    let deeds = stage.world.truth().deeds.clone();
    deeds.iter().filter(|other| *other == deed).count()
}

fn title(stage: &Stage) -> String {
    stage.world.truth().prs[0].title.clone()
}

/// Until the text of the new title is saved, and only has to be sent.
async fn until_written(stage: &Stage, id: WorkId) {
    let is_written = || {
        let store = stage.store.lock().expect("the store");
        let notes = store.notes(NoteKind::Proof, id).expect("load").items;
        notes
            .iter()
            .any(|note| note.json.to_string().contains("Retitle"))
    };
    while !is_written() {
        sleep(SHORT / 10).await;
    }
}

async fn until_asked(stage: &Stage, id: WorkId, check: &str) {
    let hold = stage.until_held(id).await;
    assert_eq!(hold, Hold::Needs(Need::CheckNeedsYou(check.into())));
}

#[tokio::test(start_paused = true)]
async fn a_refused_title_is_changed_once_and_the_work_goes_on() {
    for is_for_edits in [true, false] {
        let check = TitleCheck {
            is_for_edits,
            ..CHECK
        };
        let (stage, id) = office_in(plan(check), [finds_nothing()]).await;

        stage.until_phase(id, Phase::Clean).await;

        assert_eq!(title(&stage), BETTER);
        assert_eq!(count(&stage, "Retitle"), 1);
        // GitHub doesn't start this one by itself.
        assert_eq!(count(&stage, "Rerun"), usize::from(!is_for_edits));
        assert_eq!(stage.work(id).round, 0);
        assert_eq!(jobs(&stage).len(), 3, "no agent heard of it");
        // Our part of the description is still known as ours.
        let part = stage.world.truth().prs[0].part.clone().expect("a part");
        assert!(part.contains("nothing that is left to do"), "{part}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_title_that_is_refused_again_is_a_question_and_stays() {
    let check = TitleCheck {
        wants: "Release: ",
        ..CHECK
    };
    let (mut stage, id) = office_in(plan(check), [finds_nothing()]).await;
    until_asked(&stage, id, "PR title").await;
    assert_eq!(title(&stage), BETTER);

    stage.restart().await;
    stage.wish(id, Wish::Go).await;
    until_asked(&stage, id, "PR title").await;
    assert_eq!(count(&stage, "Retitle"), 1);

    // The user can write one that fits.
    stage.world.truth().rename("Release: cards");
    stage.wish(id, Wish::Go).await;
    stage.until_phase(id, Phase::Clean).await;
    assert_eq!(title(&stage), "Release: cards");
}

/// A public one tells nothing about the story, also in its second title.
#[tokio::test(start_paused = true)]
async fn a_public_title_stays_without_the_story() {
    let public = Plan {
        is_public: true,
        message: Some("Change by an agent".into()),
        ..plan(CHECK)
    };
    let (stage, id) = office_in(public, [finds_nothing()]).await;

    stage.until_phase(id, Phase::Clean).await;

    assert_eq!(title(&stage), "feat: change by an agent");
}

/// Where people may read about the story, it would get the key.
#[tokio::test(start_paused = true)]
async fn a_public_title_never_gets_the_key_of_the_story() {
    let title_of_change = "feat: change by an agent";
    let public = Plan {
        is_public: true,
        titles: vec!["feat: a card".into(); 10],
        message: Some(title_of_change.into()),
        ..plan(TitleCheck {
            wants: "never",
            ..CHECK
        })
    };
    let (stage, id) = office_in(public, [finds_nothing()]).await;

    until_asked(&stage, id, "PR title").await;

    assert_eq!(title(&stage), title_of_change);
    assert_eq!(count(&stage, "Retitle"), 0);
}

/// The repo was private when the title was written.
#[tokio::test(start_paused = true)]
async fn a_title_with_the_story_is_not_written_again_once_the_repo_is_public() {
    let (stage, id) = office_in(plan(CHECK), [finds_nothing()]).await;
    stage.until_phase(id, Phase::Doing(Step::Open)).await;
    while stage.world.truth().prs.is_empty() {
        sleep(SHORT / 10).await;
    }
    stage.world.truth().plan.is_public = true;

    until_asked(&stage, id, "PR title").await;

    assert_eq!(title(&stage), TITLE);
    assert_eq!(count(&stage, "Retitle"), 0);
}

#[tokio::test(start_paused = true)]
async fn the_title_of_somebody_else_is_a_question_at_once() {
    let (stage, id) = office_in(plan(CHECK), [finds_nothing()]).await;
    stage.until_phase(id, Phase::Doing(Step::Open)).await;
    while stage.world.truth().prs.is_empty() {
        sleep(SHORT / 10).await;
    }
    stage.world.truth().rename("Pay by any card");

    until_asked(&stage, id, "PR title").await;

    assert_eq!(title(&stage), "Pay by any card");
    assert_eq!(count(&stage, "Retitle"), 0);
    assert!(!stage.work(id).counts.is_retitled, "there was no try");
}

/// Between our look at the checks and the change.
#[tokio::test(start_paused = true)]
async fn a_title_that_somebody_changes_at_the_last_moment_stays() {
    let (stage, id) = office_in(plan(CHECK), [finds_nothing()]).await;
    stage.until_step(id, Step::Retitle).await;
    stage.world.truth().rename("Pay by any card");

    until_asked(&stage, id, "PR title").await;

    assert_eq!(title(&stage), "Pay by any card");
    assert_eq!(count(&stage, "Retitle"), 0);
}

/// Whoever sets a pattern wants no other title.
#[tokio::test(start_paused = true)]
async fn a_title_after_the_pattern_of_the_user_stays() {
    let team = Team::with_pr([Turn::plans(), Turn::builds("+form"), finds_nothing()]);
    team.pr.lock().expect("lock").pattern = Some("{key}: {title}".into());
    let plan = Plan {
        message: Some("PAY-1: Pay by card".into()),
        ..plan(CHECK)
    };
    let stage = Stage::with_team(plan, settings(), Some(team));
    stage.start().await;
    let id = stage.works.add(new_work(1)).await.expect("add");

    until_asked(&stage, id, "PR title").await;

    assert_eq!(title(&stage), "PAY-1: Pay by card");
    assert_eq!(count(&stage, "Retitle"), 0);
}

#[tokio::test(start_paused = true)]
async fn a_lost_answer_does_not_change_the_title_twice() {
    let (mut stage, id) = office_in(plan(CHECK), [finds_nothing()]).await;
    stage.until_step(id, Step::Retitle).await;
    stage.world.truth().plan.loses_answer = true;
    while title(&stage) == TITLE {
        sleep(SHORT / 10).await;
    }
    stage.restart().await;

    stage.until_phase(id, Phase::Clean).await;

    assert_eq!(title(&stage), BETTER);
    assert_eq!(count(&stage, "Retitle"), 1);
}

/// Nobody can say any more whether ours was there.
#[tokio::test(start_paused = true)]
async fn a_title_that_changes_while_the_answer_is_lost_stays() {
    let (mut stage, id) = office_in(plan(CHECK), [finds_nothing()]).await;
    stage.until_step(id, Step::Retitle).await;
    stage.world.truth().plan.loses_answer = true;
    while title(&stage) == TITLE {
        sleep(SHORT / 10).await;
    }
    stage.world.truth().rename("feat: pay by any card");
    stage.restart().await;

    stage.until_phase(id, Phase::Clean).await;

    assert_eq!(title(&stage), "feat: pay by any card");
    assert_eq!(count(&stage, "Retitle"), 1);
    let told = told_by(&stage, id, Step::Retitle);
    assert!(
        is_noted(&told[0], "whether its new title has reached"),
        "{told:?}"
    );
}

/// What was sent can arrive much later, so nobody sends it again before a look.
#[tokio::test(start_paused = true)]
async fn a_new_title_on_its_way_waits_while_github_is_away() {
    let (stage, id) = office_in(plan(CHECK), [finds_nothing()]).await;
    until_written(&stage, id).await;
    stage.world.truth().plan.is_offline = true;
    sleep(Duration::from_secs(10 * 60)).await;
    assert_eq!(title(&stage), TITLE);
    assert!(stage.work(id).hold.is_none(), "it only waits");
    stage.world.truth().plan.is_offline = false;

    stage.until_phase(id, Phase::Clean).await;

    assert_eq!(title(&stage), BETTER);
    assert_eq!(count(&stage, "Retitle"), 1);
}

/// Its only try is still there, since nothing has reached GitHub.
#[tokio::test(start_paused = true)]
async fn a_new_title_can_be_sent_after_a_question() {
    let (stage, id) = office_in(plan(CHECK), [finds_nothing()]).await;
    stage.until_step(id, Step::Retitle).await;
    stage.world.truth().plan.is_offline = true;

    let hold = stage.until_held(id).await;

    let is_offline =
        |need| matches!(need, Hold::Needs(Need::StepFailed { step, .. }) if step == Step::Retitle);
    assert!(is_offline(hold));
    stage.world.truth().plan.is_offline = false;
    stage.wish(id, Wish::Go).await;
    stage.until_phase(id, Phase::Clean).await;
    assert_eq!(title(&stage), BETTER);
    assert_eq!(count(&stage, "Retitle"), 1);
}

/// Another login must not change it.
#[tokio::test(start_paused = true)]
async fn another_login_changes_no_title() {
    let (stage, id) = office_in(plan(CHECK), [finds_nothing()]).await;
    stage.until_phase(id, Phase::Doing(Step::Retitle)).await;
    stage.world.truth().plan.has_other_login = true;

    let hold = stage.until_held(id).await;

    assert!(hold.to_string().contains("as somebody else now"), "{hold}");
    assert_eq!(title(&stage), TITLE);
}

/// What GitHub says about the failed run of the check for titles.
fn failure(text: &str) -> BTreeMap<u64, WhyFailed> {
    let job = FailedJob {
        id: 20,
        name: "main".into(),
        step: None,
        finding: Some(Finding {
            text: text.lines().map(Into::into).collect(),
            place: None,
            from: Source::Annotation,
            is_sure: true,
        }),
        lacks_notes: false,
        log: Log::default(),
    };
    // Of the same run, but not of this check.
    let other = FailedJob {
        id: 19,
        name: "other".into(),
        finding: None,
        ..job.clone()
    };
    let failure = WhyFailed {
        jobs: vec![other, job],
        is_workflow_broken: false,
        is_running: false,
        missing: None,
    };
    BTreeMap::from([(20, failure)])
}

/// Its name says nothing, but its first error has our whole title.
#[tokio::test(start_paused = true)]
async fn a_check_with_another_name_is_known_by_its_first_error() {
    let check = TitleCheck {
        name: "main",
        ..CHECK
    };
    for bad_looks in [Vec::new(), vec![PortError::Offline]] {
        let plan = Plan {
            failures: failure("No release type found\nin the title \"PAY-1 Pay by card\"."),
            bad_looks,
            ..plan(check)
        };
        let (stage, id) = office_in(plan, [finds_nothing()]).await;

        stage.until_phase(id, Phase::Clean).await;

        assert_eq!(title(&stage), BETTER);
        assert_eq!(stage.work(id).round, 0, "no agent heard of it");
        let read = Subject::Failure {
            repo: "shop/pay".into(),
            run: 20,
            attempt: 1,
        };
        assert_eq!(stage.world.truth().looked[0], read);
    }
}
