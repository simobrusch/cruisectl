//! The review of a second agent: what it gets, and what follows from its answer.

use serde_json::{Value, json};

use super::*;
use crate::domain::RemarkId;
use crate::domain::review::{AiFinding, Decision, FindingState, Reply, ReviewAnswer};
use crate::engine::works::review::MOST_OF_DESCRIPTION;

pub const WHY: &str = "Nobody pays in yen";

fn plan() -> Plan {
    Plan {
        message: Some("PAY-1 Pay by card".into()),
        ..Plan::default()
    }
}

/// A review that says this about the story and has these parts.
pub fn review(criterion: &str, findings: &Value, earlier: &Value) -> Turn {
    Turn::answers(json!({
        "criteria": [{
            "number": 1,
            "answer": criterion,
            "words": "The form takes one",
            "proof": { "kind": "test", "path": "src/pay.rs", "line": null, "name": "pays" },
        }],
        "description": "fits",
        "findings": findings,
        "earlier": earlier,
        "checked": ["The form"],
    }))
}

pub fn finds_nothing() -> Turn {
    review("met", &json!([]), &json!([]))
}

pub fn finding(words: &str, weight: &str) -> Value {
    json!({
        "about": "code",
        "criterion": null,
        "path": "src/pay.rs",
        "line": 2,
        "words": words,
        "weight": weight,
    })
}

pub fn finds_one() -> Turn {
    review(
        "met",
        &json!([finding("It forgets yen", "high")]),
        &json!([]),
    )
}

/// What the reviewer says to the only finding from before.
pub fn says(now: &str) -> Turn {
    let words = "Yen are in the story";
    let earlier = json!([{ "number": 1, "now": now, "line": null, "words": words }]);
    review("met", &json!([]), &earlier)
}

/// The writer changes nothing.
pub fn rejects(why: &str) -> Turn {
    Turn::answers(json!({ "cannot": null, "against": why }))
}

pub async fn office(turns: impl IntoIterator<Item = Turn>) -> (Stage, WorkId) {
    office_in(plan(), turns).await
}

/// The story is built, and these are the turns after that.
pub async fn office_in(plan: Plan, turns: impl IntoIterator<Item = Turn>) -> (Stage, WorkId) {
    let first = [Turn::plans(), Turn::builds("+form")];
    let turns = first.into_iter().chain(turns);
    let stage = Stage::with_team(plan, settings(), Some(Team::with_pr(turns)));
    stage.start().await;
    let id = stage.works.add(new_work(1)).await.expect("add");
    (stage, id)
}

pub fn jobs(stage: &Stage) -> Vec<StepJob> {
    stage.team.as_ref().expect("a team").jobs()
}

pub fn notes(stage: &Stage, id: WorkId) -> Vec<Note> {
    let store = stage.store.lock().expect("the store");
    store.notes(NoteKind::Finding, id).expect("load").items
}

pub fn kept(stage: &Stage, id: WorkId) -> ReviewAnswer {
    let notes = notes(stage, id);
    let note = notes.iter().find(|note| note.id == "review");
    serde_json::from_value(note.expect("a review").json.clone()).expect("a review")
}

pub fn only_finding(stage: &Stage, id: WorkId) -> AiFinding {
    let [finding] = &kept(stage, id).findings[..] else {
        panic!("one finding");
    };
    finding.clone()
}

/// The point of the only finding.
pub fn point(stage: &Stage, id: WorkId) -> Open {
    Open::Finding(only_finding(stage, id).id)
}

pub fn leaves(reason: &str) -> Decision {
    Decision::Rejects(crate::domain::review::Said::of(reason).expect("words"))
}

fn last_review(stage: &Stage, id: WorkId) -> StepRecord {
    let steps = stage.steps(id).into_iter();
    let mut reviews = steps.filter_map(|line| match line.part {
        StepPart::Began(record) if record.step == Step::Review => Some(record),
        _ => None,
    });
    *reviews.next_back().expect("a review")
}

pub async fn until_disputed(stage: &Stage, id: WorkId) {
    let hold = stage.until_held(id).await;
    assert_eq!(hold, Hold::Needs(Need::Disputed(vec![point(stage, id)])));
}

#[tokio::test(start_paused = true)]
async fn the_reviewer_gets_the_change_and_what_it_should_do() {
    let (stage, id) = office([finds_nothing()]).await;
    stage.until_phase(id, Phase::Clean).await;

    let job = &jobs(&stage)[2];

    let data = &job.data;
    assert_eq!(data["story"]["title"], "Pay by card");
    assert_eq!(
        data["criteria"],
        json!([{ "number": 1, "text": "Visa works" }])
    );
    let body = stage.world.truth().prs[0].body.clone();
    assert!(
        body.contains("No other agent has reviewed it yet."),
        "{body}"
    );
    let texts = json!({ "title": "PAY-1 Pay by card", "description": body });
    assert_eq!(data["pull_request"], texts);
    assert_eq!(data["commit"], "commit of start+form");
    let change = json!({
        "path": "src/pay.rs",
        "how": "changed",
        "lines": "@@ -1 +1,2 @@\n start\n+form\n",
    });
    assert_eq!(data["changes"], json!([change]));
    let tests = json!({
        "command": "just test",
        "passed": true,
        "names": ["pays", "refunds"],
        "more_names": 0,
    });
    assert_eq!(data["tests"], tests);
    assert_eq!(data.get("earlier"), None);
    assert_eq!(data.get("left_out"), None);
    assert_eq!(job.limits.turns, 50);
    for part in ["criteria", "description", "findings", "earlier", "checked"] {
        let shape = job.shape.as_ref().expect("a shape");
        assert!(shape["properties"].get(part).is_some(), "{part}");
        assert!(job.instructions.contains(&format!("`{part}`")), "{part}");
    }
    assert!(!job.instructions.contains("Pay by card"));
}

#[tokio::test(start_paused = true)]
async fn the_reviewer_knows_the_rules_of_the_repo() {
    let guide = Guide {
        files: vec![("AGENTS.md".into(), "Use tabs.".into())],
        left_out: vec!["OTHER.md, since it is no text".into()],
    };
    let plan = Plan { guide, ..plan() };
    let (stage, id) = office_in(plan, [finds_nothing()]).await;
    stage.until_phase(id, Phase::Clean).await;

    let data = &jobs(&stage)[2].data;

    let guide = json!([{ "file": "AGENTS.md", "text": "Use tabs." }]);
    assert_eq!(data["guide"], guide);
    assert_eq!(data["left_out"], json!(["OTHER.md, since it is no text"]));
}

/// Or the reviewer would say that the text lacks what comes at its end.
#[tokio::test(start_paused = true)]
async fn the_reviewer_hears_that_a_long_description_goes_on() {
    let (stage, id) = office([finds_nothing()]).await;
    stage.until_step(id, Step::AskCopilot).await;
    stage.world.truth().prs[0].body = "ä".repeat(MOST_OF_DESCRIPTION);
    stage.until_phase(id, Phase::Clean).await;

    let data = &jobs(&stage)[2].data;

    let text = data["pull_request"]["description"].as_str();
    assert_eq!(text.expect("a text").len(), MOST_OF_DESCRIPTION);
    let what = "the end of the description of the pull request, which is too long";
    assert_eq!(data["left_out"], json!([what]));
}

/// Only fresh eyes see what the writer has overlooked.
#[tokio::test(start_paused = true)]
async fn the_writers_conversation_is_never_used() {
    let (stage, id) = office([finds_one(), Turn::builds("+yen"), says("gone")]).await;
    stage.until_phase(id, Phase::Clean).await;

    let jobs = jobs(&stage);

    let ids: Vec<_> = jobs.iter().map(|job| job.conversation.id).collect();
    let [plan, build, first, fix, second] = ids[..] else {
        panic!("{ids:?}");
    };
    assert_eq!((plan, plan), (build, fix));
    assert!(first != plan && second != plan && first != second);
    for review in [&jobs[2], &jobs[4]] {
        assert!(!review.conversation.is_started);
        for part in ["plan", "orders", "failed_tests"] {
            assert_eq!(review.data.get(part), None, "{part}");
        }
        assert!(!review.data.to_string().contains("Add a form"));
    }
}

#[tokio::test(start_paused = true)]
async fn the_reviewer_cannot_write() {
    let (stage, id) = office([finds_nothing()]).await;
    stage.until_phase(id, Phase::Clean).await;
    assert_eq!(jobs(&stage)[2].rights, Rights::Read);
}

/// The folder can have files by then that nobody has pushed.
#[tokio::test(start_paused = true)]
async fn the_reviewer_reads_the_pushed_commit() {
    let (stage, id) = office([finds_nothing()]).await;
    stage.until_step(id, Step::AskCopilot).await;
    let mine = |truth: &mut Truth| {
        let folder = truth.folders.get_mut("feat/pay-1").expect("a folder");
        folder.files.push_str("+mine");
    };
    mine(&mut stage.world.truth());

    stage.until_phase(id, Phase::Clean).await;

    let team = stage.team.as_ref().expect("a team");
    let (folder, files) = team.seen.lock().expect("seen")[2].clone();
    assert_ne!(folder, "feat/pay-1");
    assert_eq!(files, "start+form");
    let truth = stage.world.truth();
    assert_eq!(truth.places, 0);
    assert_eq!(truth.folders.len(), 1, "the copy is gone");
}

#[tokio::test(start_paused = true)]
async fn a_review_that_is_not_whole_is_asked_for_once_more_and_then_the_user() {
    let half = || Turn::answers(json!({ "criteria": [], "findings": [] }));
    let (stage, id) = office([half(), finds_nothing()]).await;
    stage.until_phase(id, Phase::Clean).await;

    let silent = || {
        review(
            "not_met",
            &json!([]),
            &json!([{ "number": 9, "now": "gone", "line": null, "words": null }]),
        )
    };
    for (first, second, expected) in [
        (
            half(),
            half(),
            "the reviewer gave no answer in the form that it was asked for",
        ),
        (
            half(),
            silent(),
            "the reviewer named an earlier finding that doesn't exist",
        ),
    ] {
        let (stage, id) = office([first, second]).await;
        let hold = stage.until_held(id).await;
        let why = expected.to_string();
        let step = Step::Review;
        assert_eq!(hold, Hold::Needs(Need::StepFailed { step, why }));
        assert_eq!(notes(&stage, id), [], "it is no review");
    }
}

#[tokio::test(start_paused = true)]
async fn a_finding_is_fixed_and_the_next_reviewer_looks_whether_it_is_gone() {
    let (stage, id) = office([finds_one(), Turn::builds("+yen"), says("gone")]).await;
    stage.until_phase(id, Phase::Clean).await;

    let earlier = &jobs(&stage)[4].data["earlier"];

    let expected = json!([{
        "number": 1,
        "about": "code",
        "criterion": null,
        "path": "src/pay.rs",
        "line": 2,
        "words": "It forgets yen",
        "weight": "high",
        "state": "open",
    }]);
    assert_eq!(*earlier, expected);
    let kept = kept(&stage, id);
    assert_eq!(kept.commit, Sha("commit of start+form+yen".into()));
    assert_eq!(
        only_finding(&stage, id).state,
        FindingState::Gone { fixed: None }
    );
    assert_eq!(kept.checked[0].as_str(), "The form");
    assert_eq!(notes(&stage, id).len(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_small_finding_is_kept_but_starts_nothing() {
    let small = review("met", &json!([finding("An odd name", "low")]), &json!([]));
    let (stage, id) = office([small]).await;
    stage.until_phase(id, Phase::Clean).await;
    assert_eq!(only_finding(&stage, id).words.as_str(), "An odd name");
}

#[tokio::test(start_paused = true)]
async fn a_rejection_counts_once_the_reviewer_agrees() {
    let (stage, id) = office([finds_one(), rejects(WHY), says("gone")]).await;
    stage.until_phase(id, Phase::Clean).await;

    let earlier = &jobs(&stage)[4].data["earlier"][0];
    assert_eq!(earlier["state"], "rejected by the writer");
    assert_eq!(earlier["reason"], WHY);
    let FindingState::Rejected { reply, .. } = only_finding(&stage, id).state else {
        panic!("rejected");
    };
    assert_eq!(reply, Reply::Agrees);
}

/// It would look for the same things again and again.
#[tokio::test(start_paused = true)]
async fn the_next_reviewer_hears_what_is_settled() {
    let two = json!([
        finding("It forgets yen", "high"),
        finding("An odd name", "low")
    ]);
    let answers = json!([
        { "number": 1, "now": "gone", "line": null, "words": "Nobody has yen" },
        { "number": 2, "now": "still_there", "line": null, "words": "It is odd" },
    ]);
    let turns = [
        review("met", &two, &json!([])),
        rejects(WHY),
        review("met", &json!([finding("It pays twice", "high")]), &answers),
        Turn::builds("+once"),
        Turn::answers(json!(null)),
        Turn::answers(json!(null)),
    ];
    let (stage, id) = office(turns).await;
    stage.until_step(id, Step::Fix).await;
    let odd = Open::Finding(kept(&stage, id).findings[1].id.clone());
    let left = stage.works.decide(id, odd, leaves("It is a joke")).await;
    assert_eq!(left, Ok(()));
    stage.until_held(id).await;

    let earlier = &jobs(&stage)[6].data["earlier"];

    let agreed = "rejected by the writer, and an earlier review agreed";
    assert_eq!(earlier[0]["state"], agreed);
    assert_eq!(earlier[0]["reason"], WHY);
    assert_eq!(earlier[1]["user"], "leaves it as it is: It is a joke");
    assert_eq!(earlier[2].get("user"), None);
}

#[tokio::test(start_paused = true)]
async fn a_dispute_is_for_the_user_who_can_leave_it() {
    let (mut stage, id) = office([finds_one(), rejects(WHY), says("still_there")]).await;
    until_disputed(&stage, id).await;
    let point = point(&stage, id);
    // A yes says nothing about it.
    assert!(stage.works.wish(id, Wish::Go).await.is_err());
    stage.restart().await;

    let decided = stage
        .works
        .decide(id, point, leaves("Not in this story"))
        .await;

    assert_eq!(decided, Ok(()));
    stage.until_phase(id, Phase::Clean).await;
    // The review is as the reviewer left it, and the decision is beside it.
    assert_eq!(only_finding(&stage, id).decision, None);
    assert_eq!(notes(&stage, id).len(), 2);
    assert_eq!(jobs(&stage).len(), 5);
}

#[tokio::test(start_paused = true)]
async fn a_dispute_is_for_the_user_who_can_have_it_fixed() {
    let turns = [
        finds_one(),
        rejects(WHY),
        says("still_there"),
        Turn::builds("+yen"),
        says("gone"),
    ];
    let (stage, id) = office(turns).await;
    until_disputed(&stage, id).await;
    let point = point(&stage, id);

    let decided = stage.works.decide(id, point.clone(), Decision::Wants).await;

    assert_eq!(decided, Ok(()));
    stage.until_phase(id, Phase::Clean).await;
    let steps = stage.steps(id);
    let mut fixes = steps.iter().filter_map(|line| match &line.part {
        StepPart::Began(record) if record.step == Step::Fix => Some(&record.before.told),
        _ => None,
    });
    assert_eq!(fixes.next_back(), Some(&vec![point]));
    let earlier = &jobs(&stage)[6].data["earlier"][0];
    assert_eq!(earlier["state"], "open");
    assert_eq!(earlier["user"], "wants it to be fixed");
    assert_eq!(earlier.get("reason"), None);
}

/// Otherwise the writer could settle it alone the second time.
#[tokio::test(start_paused = true)]
async fn what_the_user_wants_fixed_can_not_be_rejected_in_silence() {
    let turns = [
        finds_one(),
        rejects(WHY),
        says("still_there"),
        rejects("I still say no"),
    ];
    let (stage, id) = office(turns).await;
    until_disputed(&stage, id).await;
    let point = point(&stage, id);
    let decide = |decision| stage.works.decide(id, point.clone(), decision);
    assert_eq!(decide(Decision::Wants).await, Ok(()));
    until_disputed(&stage, id).await;
    // It is asked about anew, so the answer from before doesn't stand in the way.
    assert_eq!(decide(leaves("Later")).await, Ok(()));
    stage.until_phase(id, Phase::Clean).await;
}

#[tokio::test(start_paused = true)]
async fn what_the_user_repairs_by_hand_is_settled() {
    let turns = [
        finds_one(),
        rejects(WHY),
        says("still_there"),
        rejects(WHY),
        says("gone"),
    ];
    let (stage, id) = office(turns).await;
    until_disputed(&stage, id).await;
    let point = point(&stage, id);
    let decided = stage.works.decide(id, point, Decision::Wants).await;
    assert_eq!(decided, Ok(()));
    until_disputed(&stage, id).await;

    stage.wish(id, Wish::TakeOver).await;
    let branch = stage.saved(id).work.branch;
    {
        let mut truth = stage.world.truth();
        let folder = truth.folders.get_mut(&branch).expect("a folder");
        folder.files.push_str("+yen");
    }
    assert_eq!(stage.works.hand_back(id).await, Ok(()));

    stage.until_phase(id, Phase::Clean).await;
    let state = only_finding(&stage, id).state;
    assert_eq!(state, FindingState::Gone { fixed: None });
}

#[tokio::test(start_paused = true)]
async fn nobody_decides_about_what_is_not_there() {
    let (stage, id) = office([finds_nothing()]).await;
    stage.until_phase(id, Phase::Clean).await;
    let decide = |point: Open| stage.works.decide(id, point, Decision::Wants);

    for point in [
        Open::Finding(FindingId("other".into())),
        Open::Remark(RemarkId("r1".into())),
        Open::Conflict(vec!["a.rs".into()]),
    ] {
        let error = decide(point).await.expect_err("nothing to decide");
        assert!(error.contains("nothing was changed"), "{error}");
    }
    assert_eq!(notes(&stage, id).len(), 1);

    let small = review("met", &json!([finding("An odd name", "low")]), &json!([]));
    let (stage, id) = office([small]).await;
    stage.until_phase(id, Phase::Clean).await;
    let point = point(&stage, id);
    stage.wish(id, Wish::Drop).await;
    let late = stage.works.decide(id, point, Decision::Wants).await;
    assert_eq!(late, Err(NOTHING_CHANGED.into()));
    assert_eq!(notes(&stage, id).len(), 1);
}

/// Without them, nobody can say whether they are true.
#[tokio::test(start_paused = true)]
async fn without_the_texts_of_the_pull_request_nobody_reviews() {
    let plan = Plan {
        hides_texts: true,
        ..plan()
    };
    let (stage, id) = office_in(plan, []).await;
    let hold = stage.until_held(id).await;
    let Hold::Needs(Need::StepFailed { step, why }) = hold else {
        panic!("{hold:?}");
    };
    assert_eq!(
        (step, why.as_str()),
        (Step::Review, "GitHub doesn't show it")
    );
    assert_eq!(jobs(&stage).len(), 2);
}

fn reviews(stage: &Stage, id: WorkId) -> usize {
    let steps = stage.steps(id).into_iter();
    let its = steps.filter(
        |line| matches!(&line.part, StepPart::Began(record) if record.step == Step::Review),
    );
    its.count()
}

fn away(minutes: i64) -> PortError {
    PortError::Busy {
        until: fixtures::at(1_000_000) + SignedDuration::from_mins(minutes),
    }
}

#[tokio::test(start_paused = true)]
async fn a_review_goes_on_once_github_answers_again() {
    for errors in [
        vec![PortError::Offline],
        vec![PortError::NoAnswer("It is down.".into()); 3],
        vec![away(20); 4],
        vec![PortError::NotSent("The line is full.".into()); 4],
    ] {
        let plan = Plan {
            bad_texts: errors.clone(),
            ..plan()
        };
        let (stage, id) = office_in(plan, [finds_nothing()]).await;
        stage.until_phase(id, Phase::Clean).await;
        assert_eq!(reviews(&stage, id), errors.len() + 1, "{errors:?}");
        let attempts = last_review(&stage, id).attempt;
        assert_eq!(attempts, 1, "{errors:?} cost a try");
    }
}

/// GitHub names a later time at each look.
#[tokio::test(start_paused = true)]
async fn a_review_that_waits_for_github_keeps_no_place() {
    let bad_texts = (1..=6).rev().map(|time| away(60 * time)).collect();
    let mut settings = settings();
    settings.limits.agents = 1;
    let turns = [Turn::plans(), Turn::builds("+form"), Turn::plans()];
    let plan = Plan {
        bad_texts,
        ..plan()
    };
    let stage = Stage::with_team(plan, settings, Some(Team::with_pr(turns)));
    stage.start().await;
    let id = stage.works.add(new_work(1)).await.expect("add");
    stage.until_step(id, Step::Review).await;
    let began = stage.world.time();

    let other = stage.works.add(new_work(2)).await.expect("add");
    stage.until_step(other, Step::Plan).await;

    let waited = stage.world.time().duration_since(began);
    assert!(waited < SignedDuration::from_mins(2), "{waited:?}");
    assert_eq!(stage.work(id).hold, None);
}

/// All looks together have one limit, also over a restart.
#[tokio::test(start_paused = true)]
async fn a_github_that_stays_away_is_a_question_after_an_hour() {
    let plan = Plan {
        bad_texts: vec![PortError::Offline; 100],
        ..plan()
    };
    let (mut stage, id) = office_in(plan, []).await;
    stage.until_step(id, Step::Review).await;
    let began = stage.world.time();
    sleep(Duration::from_secs(40 * 60)).await;
    assert_eq!(stage.work(id).hold, None);
    stage.restart().await;

    let hold = stage.until_held(id).await;

    let need = Need::WaitedTooLong(Why::Unreachable);
    assert_eq!(hold, Hold::Needs(need));
    let waited = stage.world.time().duration_since(began);
    assert!(waited > SignedDuration::from_mins(55), "{waited:?}");
    assert!(waited < SignedDuration::from_mins(75), "{waited:?}");
}

/// Jira can take minutes, and until then the user can change their mind.
#[tokio::test(start_paused = true)]
async fn what_the_user_forbids_while_the_story_is_read_never_starts() {
    let (stage, id) = office([finds_nothing()]).await;
    stage.until_step(id, Step::AskCopilot).await;
    let team = stage.team.as_ref().expect("a team");
    *team.story_takes.lock().expect("a time") = Duration::from_secs(120);
    stage.until_step(id, Step::Review).await;
    sleep(Duration::from_secs(60)).await;
    let why = "Your settings don't allow it any more";
    *team.means.lock().expect("means") = Err(Failure {
        why: why.into(),
        again: false,
    });

    let text = stage.until_held(id).await.to_string();

    assert!(text.contains(why), "{text}");
    assert_eq!(jobs(&stage).len(), 2, "no reviewer has begun");
}

/// The same for a word about a finding.
#[tokio::test(start_paused = true)]
async fn a_reviewer_hears_what_the_user_has_decided_while_the_story_was_read() {
    let (stage, id) = office([finds_one(), Turn::builds("+yen"), says("still_there")]).await;
    stage.until_step(id, Step::Fix).await;
    let point = point(&stage, id);
    let team = stage.team.as_ref().expect("a team");
    *team.story_takes.lock().expect("a time") = Duration::from_secs(120);
    stage.until_step(id, Step::Review).await;
    sleep(Duration::from_secs(60)).await;
    let decided = stage.works.decide(id, point, leaves("It is a joke")).await;
    assert_eq!(decided, Ok(()));
    stage.until_phase(id, Phase::Clean).await;
    let earlier = &jobs(&stage)[4].data["earlier"][0];
    assert_eq!(earlier["user"], "leaves it as it is: It is a joke");
}

#[tokio::test(start_paused = true)]
async fn a_login_that_is_gone_is_asked_about_at_once() {
    let error = PortError::Login {
        problem: LoginProblem::Rejected,
        text: "GitHub refused the login.".into(),
    };
    let plan = Plan {
        bad_texts: vec![error],
        ..plan()
    };
    let (stage, id) = office_in(plan, []).await;
    let text = stage.until_held(id).await.to_string();
    assert!(text.contains("GitHub refused the login"), "{text}");
    assert_eq!(reviews(&stage, id), 1);
}

/// The user has handed the story to another program, and cruisectl has picked this one.
#[tokio::test(start_paused = true)]
async fn a_question_about_the_reviewer_names_it() {
    let missing = StepEnd::Failed {
        why: "The program of the agent isn't installed".into(),
        again: false,
    };
    for (end, words) in [
        (
            StepEnd::Login("opencode auth login".into()),
            "The second agent, which reviews the change, needs a login. Run \"opencode auth login\"",
        ),
        (
            missing,
            "The review by a second agent failed: \"Claude Code: The program of the agent isn't \
             installed\".",
        ),
    ] {
        let (stage, id) = office([Turn::ends(end)]).await;
        let text = stage.until_held(id).await.to_string();
        assert!(text.starts_with(words), "{text}");
        assert!(text.contains("another \"reviewer\""), "{text}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_review_that_was_cut_off_begins_anew() {
    let (mut stage, id) = office([finds_nothing()]).await;
    stage.until_step(id, Step::Review).await;
    stage.restart().await;
    stage.until_phase(id, Phase::Clean).await;
    assert_eq!(notes(&stage, id).len(), 1);
    assert!(!jobs(&stage)[2].conversation.is_started);
}

/// The reviewer isn't the one who has to follow the new story.
#[tokio::test(start_paused = true)]
async fn the_writer_hears_of_a_change_that_the_reviewer_has_read() {
    let (stage, id) = office([finds_one(), Turn::builds("+yen"), says("gone")]).await;
    stage.until_step(id, Step::Review).await;
    stage.world.truth().plan.message = Some("PAY-1 Pay by card or yen".into());
    let team = stage.team.as_ref().expect("a team");
    team.change_story(|story| story.title = "Pay by card or yen".into());
    stage.until_phase(id, Phase::Clean).await;
    let fix = &jobs(&stage)[3];
    assert_eq!(fix.data["story"]["title"], "Pay by card or yen");
    assert!(fix.instructions.contains("The story has changed"));
}

/// The words of such comments aren't read from GitHub yet.
#[tokio::test(start_paused = true)]
async fn a_rejected_comment_is_never_settled_without_a_reviewer() {
    let (stage, id) = office([finds_nothing()]).await;
    stage.until_phase(id, Phase::Clean).await;
    let mut saved = stage.saved(id);
    saved.work.rejected = vec![Rejection {
        point: Open::Remark(RemarkId("r1".into())),
        reason: WHY.into(),
    }];
    let record = last_review(&stage, id);
    let words = stage.words();

    let job = words.job(&saved, &record).await;

    let why = "This version of cruisectl can't do that yet".into();
    let failure = Failure { why, again: false };
    assert_eq!(job.err(), Some(failure.into()));
}

/// Or it would take what is missing for something that never was.
#[tokio::test(start_paused = true)]
async fn a_reviewer_hears_what_nobody_can_read_or_knows() {
    let (stage, id) = office([finds_one(), rejects(WHY), says("still_there")]).await;
    until_disputed(&stage, id).await;
    let mut saved = stage.saved(id);
    let record = last_review(&stage, id);
    let lacks = async |saved: &SavedWork, what: &str| {
        let job = stage.words().job(saved, &record).await.expect("a job").job;
        let left_out = job.data.get("left_out").map(Value::to_string);
        left_out.is_some_and(|left_out| left_out.contains(what))
    };
    let (found, tests) = ("earlier reviews have found", "what the tests said");
    assert!(!lacks(&saved, found).await && !lacks(&saved, tests).await);

    // The tests ran on other files.
    let mut other = record.clone();
    other.before.head = Some(Sha("commit of start".into()));
    let job = stage.words().job(&saved, &other).await.expect("a job").job;
    assert_eq!(job.data.get("tests"), None);
    assert!(job.data["left_out"].to_string().contains(tests));

    stage.damage("UPDATE findings SET json = 'x'");
    assert!(lacks(&saved, found).await);
    // Without the pull request, there is nothing to compare.
    saved.work.pr = None;
    assert!(stage.words().job(&saved, &record).await.is_err());
}

/// One of them can have reached its limit while the other one can go on.
#[tokio::test(start_paused = true)]
async fn a_review_counts_for_the_program_that_does_it() {
    let (stage, id) = office([finds_nothing()]).await;
    let mut saved = stage.saved(id);
    saved.beside.agent = Some("claude".into());
    let settings = Settings {
        reviewers: vec![Reviewer {
            repo: saved.work.repo.clone(),
            writer: "claude".into(),
            program: "opencode".into(),
        }],
        ..settings()
    };
    let words = stage.words();
    let does = |step| words.program(&saved, step, &settings);
    assert_eq!(does(Step::Review), "opencode");
    assert_eq!(
        (does(Step::Plan), does(Step::Fix)),
        ("claude".into(), "claude".into())
    );
}
