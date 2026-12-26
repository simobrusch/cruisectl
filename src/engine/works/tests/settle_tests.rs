//! What a page has for a work that asks about weakened checks or about a dispute.

use serde_json::json;

use super::review_tests::*;
use super::*;
use crate::ai::Program;
use crate::domain::review::{Described, FindingState, Reply, Said};
use crate::domain::weakened::{ChangedLine, ControlFile, Controls, LinePart};
use crate::engine::works::settle::to_settle;

async fn asked(stage: &Stage, id: WorkId) -> Option<ToSettle> {
    stage.works.page(id).await.expect("a page").to_settle
}

async fn weakened() -> (Stage, WorkId) {
    let plan = Plan {
        weakened: Some("w1".into()),
        ..Plan::default()
    };
    let (stage, ids) = Stage::with(plan, settings(), 1).await;
    stage.until_held(ids[0]).await;
    (stage, ids[0])
}

async fn disputed() -> (Stage, WorkId) {
    let (stage, id) = office([finds_one(), rejects(WHY), says("still_there")]).await;
    until_disputed(&stage, id).await;
    (stage, id)
}

fn dispute(asked: Option<ToSettle>) -> Dispute {
    match asked.expect("a question").what {
        Unsettled::Disputed(dispute) => dispute,
        Unsettled::Weakened(_) => panic!("weakened checks"),
    }
}

fn changes(asked: Option<ToSettle>) -> Vec<AskedChange> {
    match asked.expect("a question").what {
        Unsettled::Weakened(changes) => changes,
        Unsettled::Disputed(_) => panic!("a dispute"),
    }
}

fn no_notes() -> Loaded<Note> {
    Loaded {
        items: Vec::new(),
        problems: Vec::new(),
    }
}

#[tokio::test(start_paused = true)]
async fn a_page_shows_the_weakened_checks_that_the_work_asks_about() {
    let (stage, id) = weakened().await;

    let asked = asked(&stage, id).await.expect("a question");

    assert_eq!(asked.since, stage.work(id).since);
    let expected = AskedChange {
        id: WeakId("w1".into()),
        change: Some(weak_change("w1")),
    };
    assert!(asked.what == Unsettled::Weakened(vec![expected]));
}

/// What it asked last is still saved.
#[tokio::test(start_paused = true)]
async fn a_work_that_is_over_has_nothing_to_settle() {
    let (stage, id) = weakened().await;
    let mut saved = stage.saved(id);
    assert!(to_settle(&saved, &no_notes()).is_some());

    saved.work.phase = Phase::Dropped;

    assert!(to_settle(&saved, &no_notes()).is_none());
}

/// Those that are accepted are no question any more.
#[tokio::test(start_paused = true)]
async fn a_page_has_nothing_to_settle_once_all_is_accepted() {
    let (stage, id) = weakened().await;
    let checks = vec![WeakId("w1".into())];
    let accepted = stage.works.accept(id, checks, "It was a bad test.").await;
    assert_eq!(accepted, Ok(()));

    assert!(asked(&stage, id).await.is_none());
}

/// Otherwise the user would say yes to something that they have never seen.
#[tokio::test(start_paused = true)]
async fn a_change_that_nobody_knows_is_named_as_such() {
    let (stage, id) = weakened().await;
    let mut saved = stage.saved(id);
    saved.beside.weakened.as_mut().expect("checks").clear();
    for lost in [Some(Vec::new()), None] {
        saved.beside.weakened = lost;
        let [change] = &changes(to_settle(&saved, &no_notes()))[..] else {
            panic!("one change");
        };
        assert_eq!(change.id, WeakId("w1".into()));
        assert!(change.change.is_none());
    }
}

#[tokio::test(start_paused = true)]
async fn a_page_shows_what_both_agents_say_about_a_dispute() {
    let (stage, id) = disputed().await;

    let asked = asked(&stage, id).await;

    assert_eq!(
        asked.as_ref().map(|asked| asked.since),
        Some(stage.work(id).since)
    );
    let dispute = dispute(asked);
    assert_eq!(dispute.by.as_deref(), Some("claude"));
    assert_eq!(dispute.description, Some(Described::Fits));
    assert_eq!(dispute.checked, ["The form"]);
    let [point] = &dispute.points[..] else {
        panic!("one point");
    };
    assert_eq!(point.point, super::review_tests::point(&stage, id));
    assert_eq!(point.reason.as_deref(), Some(WHY));
    assert!(!point.is_answer_lost);
    let finding = point.finding.as_ref().expect("a finding");
    assert_eq!(finding.words.as_str(), "It forgets yen");
    let more = finding.more.as_ref().map(Said::as_str);
    assert_eq!(more, Some("Yen are in the story"));
    let reply = match &finding.state {
        FindingState::Rejected { reply, .. } => Some(*reply),
        _ => None,
    };
    assert_eq!(reply, Some(Reply::No));
}

/// The rest of it is in the pull request or in no question.
#[tokio::test(start_paused = true)]
async fn a_page_has_only_the_points_that_are_still_asked_about() {
    let two = json!([
        finding("It forgets yen", "high"),
        finding("It pays twice", "high")
    ]);
    let answers = json!([
        { "number": 1, "now": "still_there", "line": null, "words": "Look" },
        { "number": 2, "now": "still_there", "line": null, "words": "Look" },
    ]);
    let turns = [
        review("met", &two, &json!([])),
        rejects(WHY),
        review("met", &json!([]), &answers),
    ];
    let (stage, id) = office(turns).await;
    let Hold::Needs(Need::Disputed(points)) = stage.until_held(id).await else {
        panic!("no question");
    };
    let first = points[0].clone();
    assert_eq!(stage.works.decide(id, first, leaves("Later")).await, Ok(()));

    let dispute = dispute(asked(&stage, id).await);

    let [point] = &dispute.points[..] else {
        panic!("one point");
    };
    assert_eq!(point.point, points[1]);
}

/// The settings can change while the review gets its data, for example the story from Jira.
#[tokio::test(start_paused = true)]
async fn a_review_names_the_program_that_did_it() {
    let (stage, id) = office([finds_nothing()]).await;
    let team = stage.team.as_ref().expect("a team");
    let mut next = team.means.lock().expect("means").clone().expect("means");
    next.choice.program = Program::OpenCode;
    *team.next_means.lock().expect("means") = Some(next);

    stage.until_phase(id, Phase::Clean).await;

    let jobs = jobs(&stage);
    let program = jobs.last().map(|job| job.choice.program);
    assert_eq!(program, Some(Program::OpenCode));
    let notes = super::review_tests::notes(&stage, id);
    let review = notes.iter().find(|note| note.id == "review");
    assert_eq!(review.expect("a review").json["by"], "opencode");
}

/// An empty page would look as if the agents had nothing to say.
#[tokio::test(start_paused = true)]
async fn a_dispute_without_its_words_says_what_is_left() {
    let (stage, id) = disputed().await;
    stage.damage("UPDATE findings SET json = 'x' WHERE id = 'review'");

    let page = stage.works.page(id).await.expect("a page");

    let lost = "Some of what the review has found can't be read any more.";
    assert!(page.unread.iter().any(|text| text == lost));
    let dispute = dispute(page.to_settle);
    assert_eq!((dispute.by, dispute.description), (None, None));
    let [point] = &dispute.points[..] else {
        panic!("one point");
    };
    assert!(point.finding.is_none());
    assert_eq!(point.reason.as_deref(), Some(WHY));
}

/// The user has to know why they are asked again.
#[tokio::test(start_paused = true)]
async fn an_answer_that_nobody_can_read_is_named() {
    let (stage, id) = office([finds_one(), rejects(WHY), says("still_there")]).await;
    until_disputed(&stage, id).await;
    let mut saved = stage.saved(id);
    let mut notes = notes(&stage, id);
    let Open::Finding(finding) = super::review_tests::point(&stage, id) else {
        panic!("a finding");
    };
    notes.push(Note {
        id: finding.0,
        version: 9,
        json: json!({}),
    });
    let notes = Loaded {
        items: notes,
        problems: Vec::new(),
    };
    saved.beside.weakened = None;

    let dispute = dispute(to_settle(&saved, &notes));

    assert!(dispute.points[0].is_answer_lost);
}

/// All of these come from a repo or from an agent.
#[tokio::test(start_paused = true)]
async fn what_is_to_settle_is_safe_to_show() {
    const EVIL: &str = "a\u{1b}[2J\u{202e}b";
    let (stage, id) = weakened().await;
    let mut saved = stage.saved(id);
    let part = || LinePart {
        skipped: 0,
        text: EVIL.into(),
    };
    let controls = WeakChange::Controls(Controls {
        id: WeakId("w1".into()),
        files: vec![ControlFile {
            path: EVIL.into(),
            old_path: Some(EVIL.into()),
            words: vec![EVIL.into()],
            lines: vec![ChangedLine {
                is_new: true,
                number: 1,
                below: Some(vec![part()]),
                parts: vec![part()],
            }],
            hidden_old: 0,
            hidden_new: 0,
        }],
        more: 0,
    });
    let WeakChange::Check(weak) = weak_change("w1") else {
        panic!("a check");
    };
    let check = WeakChange::Check(Weakened {
        path: EVIL.into(),
        was: format!("{EVIL}\n{EVIL}"),
        now: EVIL.into(),
        words: EVIL.into(),
        ..weak
    });
    let mut all = Vec::new();
    for change in [controls, check] {
        let agreed = None;
        saved.beside.weakened = Some(vec![SeenChange { change, agreed }]);
        all.push(to_settle(&saved, &no_notes()));
    }
    // A line break in it is one of the file.
    let shown = changes(all[1].clone());
    let Some(WeakChange::Check(weak)) = &shown[0].change else {
        panic!("a check");
    };
    assert_eq!(weak.was.lines().count(), 2);
    // The user has to see what colleagues can see in the pull request.
    assert_eq!(weak.now, "a<U+001B>[2J<U+202E>b");

    let (stage, id) = disputed().await;
    let evil = "It forgets\\u001b[2J yen";
    stage.damage(&format!(
        "UPDATE findings SET json = replace(replace(replace(replace(json, 'It forgets yen', '{evil}'),
         'src/pay.rs', 'src/{evil}'), 'Yen are', '{evil}'), 'The form', '{evil}')"
    ));
    all.push(asked(&stage, id).await);
    let point = &dispute(all[2].clone()).points[0];
    let finding = point.finding.as_ref().expect("a finding");
    assert_eq!(finding.words.as_str(), "It forgets[2J yen");
    let place = finding.place.as_ref().expect("a place");
    assert_eq!(place.path, "src/It forgets<U+001B>[2J yen");

    let named = |asked| serde_json::to_string(asked).expect("json");
    let named = |asked| named(asked).matches("a<U+001B>[2J<U+202E>b").count();
    assert_eq!([named(&all[0]), named(&all[1])], [5, 5]);

    let json = serde_json::to_string(&all).expect("json");
    for hidden in ["\\u001b", "\u{202e}"] {
        assert!(!json.contains(hidden), "{json}");
    }
}
