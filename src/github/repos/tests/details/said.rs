//! Comments and reviews, and who still waits for an answer.

use std::slice;

use super::*;
use crate::domain::{Answered, RemarkKind, Talk, ThreadKind};
use crate::github::one::TALK;

const EARLY: &str = "2026-12-23T08:00:00Z";
const LATE: &str = "2026-12-23T09:00:00Z";

/// The pull request is of this one.
fn lena() -> Value {
    person(102, "lena")
}

fn jonas() -> Value {
    person(103, "jonas")
}

fn copilot() -> Value {
    json!({
        "__typename": "Bot", "databaseId": 901, "login": "copilot-pull-request-reviewer",
    })
}

fn comment(id: &str, author: &Value, at: &str) -> Value {
    json!({
        "id": id,
        "author": author,
        "createdAt": at,
        "body": "Why not `backoff()`?",
        "isCopilotCodeReview": false,
        "state": "SUBMITTED",
    })
}

fn thread(is_resolved: bool, comments: &[Value]) -> Value {
    json!({
        "id": "PRRT_1",
        "isResolved": is_resolved,
        "isOutdated": false,
        "path": "src/webhook.rs",
        "line": 42,
        "originalLine": 40,
        "viewerCanReply": true,
        "viewerCanResolve": true,
        "comments": {"totalCount": comments.len(), "nodes": comments},
    })
}

fn review(id: &str, author: &Value, state: &str, at: &str, body: &str) -> Value {
    json!({
        "id": id,
        "author": author,
        "state": state,
        "submittedAt": at,
        "createdAt": at,
        "body": body,
        "commit": {"oid": "a1"},
        "isCopilotCodeReview": false,
        "copilotCodeReviewEffort": null,
    })
}

/// What Copilot writes after it has really looked at the newest commit.
fn overview() -> Value {
    let body = "<!-- ccr-overview-v2 -->\n## Copilot's findings\nTwo comments.";
    let mut review = review("PRR_1", &copilot(), "COMMENTED", LATE, body);
    review["isCopilotCodeReview"] = json!(true);
    review["copilotCodeReviewEffort"] = json!("BALANCED");
    review
}

/// Whether each remark waits for an answer.
fn open(pr: &Pr) -> Vec<(&str, bool)> {
    let remarks = pr.remarks.as_ref().expect("they were read").iter();
    remarks
        .map(|remark| (remark.id.0.as_str(), remark.open))
        .collect()
}

fn open_remark(id: &str) -> Flaw {
    Flaw::OpenAiRemark(RemarkId(id.into()))
}

#[tokio::test(start_paused = true)]
async fn a_comment_of_a_colleague_waits_until_the_author_answers() {
    let ask = comment("1", &jonas(), EARLY);
    let answer = comment("2", &lena(), LATE);
    let too_early = comment("0", &lena(), "2026-12-23T07:00:00Z");
    for (threads, expected) in [
        (thread(false, slice::from_ref(&ask)), vec![("1", true)]),
        (thread(true, slice::from_ref(&ask)), vec![("1", false)]),
        (
            thread(false, &[ask.clone(), answer.clone()]),
            vec![("1", false), ("2", false)],
        ),
        (
            thread(false, &[too_early, ask.clone()]),
            vec![("0", false), ("1", true)],
        ),
    ] {
        let pr = read(with(&json!({"threads": [threads]}))).await;
        assert_eq!(open(&pr), expected);
        assert!(is_clean(&pr), "that is not about people: {:?}", pr.clean);
    }

    let pr = read(with(&json!({"comments": [ask.clone()]}))).await;
    assert_eq!(open(&pr), [("1", true)]);
    let pr = read(with(&json!({"comments": [ask, answer]}))).await;
    assert_eq!(open(&pr), [("1", false), ("2", false)]);
}

/// A draft is only visible to whoever writes it, so nobody has got that answer.
#[tokio::test(start_paused = true)]
async fn a_draft_is_no_answer() {
    let mut draft = comment("2", &lena(), LATE);
    draft["state"] = json!("PENDING");
    let threads = [thread(false, &[comment("1", &jonas(), EARLY), draft])];
    let mut pending = review("PRR_1", &lena(), "PENDING", LATE, "Not sent");
    pending["submittedAt"] = Value::Null;
    let lists = json!({"threads": threads, "reviews": [pending]});
    let world = world(with(&lists)).await;

    let pr = only(world.fetch(&whole()).await);

    assert_eq!(open(&pr), [("1", true)]);
    assert_eq!(pr.reviewers, []);
    assert!(world.talk().has_pending_review);
}

/// Whoever approves has seen what became of their words.
#[tokio::test(start_paused = true)]
async fn an_approval_settles_what_its_author_said_before() {
    let wants = review("1", &jonas(), "CHANGES_REQUESTED", EARLY, "Add a test.");
    let pr = read(with(&json!({"reviews": [wants.clone()]}))).await;
    assert_eq!(open(&pr), [("1", true)]);

    let fine = review("2", &jonas(), "APPROVED", LATE, "Nice!");
    let pr = read(with(&json!({"reviews": [wants, fine]}))).await;
    assert_eq!(open(&pr), [("1", false), ("2", false)]);
}

#[tokio::test(start_paused = true)]
async fn a_comment_of_an_ai_is_open_until_its_thread_is_resolved() {
    let robot = robot();
    let threads = |is_resolved| {
        let answer = comment("2", &lena(), LATE);
        json!({"threads": [thread(is_resolved, &[comment("1", &robot, EARLY), answer])]})
    };
    let pr = read(with(&threads(false))).await;
    assert_eq!(flaws(&pr), [open_remark("1")]);
    assert_eq!(open(&pr)[0], ("1", true));

    let pr = read(with(&threads(true))).await;
    assert!(is_clean(&pr), "{:?}", pr.clean);

    let below = json!({"comments": [comment("3", &robot, EARLY)]});
    assert_eq!(flaws(&read(with(&below)).await), [open_remark("3")]);
}

#[tokio::test(start_paused = true)]
async fn copilot_is_the_same_under_both_names() {
    let mut listed = copilot();
    listed["login"] = json!("Copilot-Pull-Request-Reviewer[bot]");
    listed["databaseId"] = Value::Null;
    let mut overview = overview();
    overview["author"] = listed;
    let mut pr = with(&json!({"reviews": [overview]}));
    pr["reviewRequests"] = json!({"totalCount": 1, "nodes": [
        {"asCodeOwner": false, "requestedReviewer": copilot()},
    ]});

    let pr = read(pr).await;

    let names: Vec<_> = pr
        .reviewers
        .iter()
        .map(|review| review.person.name.as_str())
        .collect();
    assert_eq!(names, ["copilot-pull-request-reviewer"]);
    assert_eq!(pr.reviewers[0].verdict, Verdict::Waiting);

    // An account of a person that the settings call an AI.
    let world = world(with(&json!({"comments": [comment("1", &jonas(), EARLY)]}))).await;
    world
        .cloud
        .watch(vec![PAY.into()], vec!["Jonas[bot]".into()]);
    let pr = only(world.fetch(&whole()).await);
    assert_eq!(flaws(&pr), [open_remark("1")]);
}

#[tokio::test(start_paused = true)]
async fn a_real_overview_of_copilot_is_a_summary() {
    let pr = read(with(&json!({"reviews": [overview()]}))).await;

    assert_eq!(flaws(&pr), [open_remark("PRR_1")]);
    let remarks = pr.remarks.expect("they were read");
    assert_eq!(remarks[0].kind, RemarkKind::Summary);
    let words = pr.reviewers[0].ai.as_ref().expect("an AI");
    assert_eq!(words.effort.as_deref(), Some("balanced"));
    assert_eq!(words.first_line, "## Copilot's findings");
    assert_eq!(pr.reviewers[0].verdict, Verdict::Commented);
}

/// One that failed looks like one that found nothing.
#[tokio::test(start_paused = true)]
async fn a_review_of_copilot_that_proves_nothing_is_a_doubt() {
    let says = "Copilot was unable to review this pull request.";
    let mut unable = overview();
    unable["body"] = json!(says);
    let mut without_effort = overview();
    without_effort["copilotCodeReviewEffort"] = Value::Null;
    let mut old = overview();
    old["commit"]["oid"] = json!("a0");
    let who = || "copilot-pull-request-reviewer".to_string();
    let unclear = |says: &str| Gap::AiReviewUnclear {
        who: who(),
        says: says.into(),
    };
    for (review, gap) in [
        (unable.clone(), unclear(says)),
        (without_effort, unclear("## Copilot's findings")),
        (old.clone(), Gap::AiReviewOutdated(who())),
    ] {
        let pr = read(with(&json!({"reviews": [review]}))).await;
        assert_eq!(unproven(&pr), [gap]);
    }

    // Only its newest one counts.
    old["id"] = json!("PRR_0");
    old["submittedAt"] = json!(EARLY);
    unable["submittedAt"] = json!(EARLY);
    let pr = read(with(&json!({"reviews": [old, unable, overview()]}))).await;
    assert_eq!(flaws(&pr), [open_remark("PRR_1")]);
}

#[tokio::test(start_paused = true)]
async fn a_review_of_an_ai_that_wants_changes_is_open_until_its_next_one() {
    let wants = review("1", &robot(), "CHANGES_REQUESTED", EARLY, "Two problems.");
    let fine = review("2", &robot(), "APPROVED", LATE, "");
    let pr = read(with(&json!({"reviews": [wants.clone()]}))).await;
    assert_eq!(flaws(&pr), [open_remark("1")]);

    let pr = read(with(&json!({"reviews": [wants, fine]}))).await;
    assert!(is_clean(&pr), "{:?}", pr.clean);

    let dismissed = review("1", &robot(), "DISMISSED", EARLY, "Two problems.");
    let pr = read(with(&json!({"reviews": [dismissed]}))).await;
    assert!(is_clean(&pr), "{:?}", pr.clean);
}

/// It says what it wants beside the text, or not at all.
#[tokio::test(start_paused = true)]
async fn an_ai_that_wants_changes_needs_no_words() {
    for body in ["", "<!-- robot: changes -->", "<!-- open", "\u{200b}"] {
        let wants = |author: &Value| review("1", author, "CHANGES_REQUESTED", EARLY, body);
        let pr = read(with(&json!({"reviews": [wants(&robot())]}))).await;
        assert_eq!(flaws(&pr), [open_remark("1")], "{body:?}");

        // That of a person is among the reviews, and there is nothing to answer.
        let pr = read(with(&json!({"reviews": [wants(&jonas())]}))).await;
        assert_eq!(open(&pr), [], "{body:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn whoever_only_commented_is_a_reviewer_too() {
    let reviews = json!([
        review("1", &jonas(), "COMMENTED", EARLY, ""),
        review("2", &jonas(), "COMMENTED", LATE, ""),
        review("3", &lena(), "COMMENTED", LATE, ""),
    ]);
    let pr = read(with(&json!({"reviews": reviews}))).await;

    let given: Vec<_> = pr.reviewers.iter().collect();
    assert_eq!(given.len(), 1, "the author reviews nothing: {given:?}");
    assert_eq!(given[0].person.name, "jonas");
    assert_eq!(given[0].verdict, Verdict::Commented);
    assert_eq!(given[0].asked, Some(LATE.parse().expect("a time")));
}

#[tokio::test(start_paused = true)]
async fn when_a_review_was_asked_for_is_known() {
    let mut pr = with(&json!({"asked": [
        {"createdAt": EARLY, "requestedReviewer": jonas()},
        {"createdAt": LATE, "requestedReviewer": jonas()},
        {"createdAt": LATE, "requestedReviewer": lena()},
    ]}));
    pr["reviewRequests"] = json!({"totalCount": 1, "nodes": [
        {"asCodeOwner": false, "requestedReviewer": jonas()},
    ]});

    let pr = read(pr).await;

    assert_eq!(pr.reviewers[0].asked, Some(LATE.parse().expect("a time")));
}

/// Reading them again would only take time.
#[tokio::test(start_paused = true)]
async fn the_texts_are_kept_for_whoever_opens_them() {
    let odd = "Look \u{1b}[31mhere\u{202e}\n\n```suggestion\nlet x = 1;\n```";
    let mut said = comment("1", &robot(), EARLY);
    said["body"] = json!(odd);
    said["diffHunk"] = json!("@@ -40,2 +40,2 @@ fn retry() {\n-let y = 0;\n+let y = 1;");
    let threads = [thread(true, &[said])];
    let comments = [comment("2", &jonas(), LATE)];
    let world = world(with(&json!({"threads": threads, "comments": comments}))).await;
    world.fetch(&whole()).await;

    let talk = world.talk();

    assert_eq!(talk.threads.len(), 2);
    let first = &talk.threads[0];
    assert_eq!((first.kind, first.is_resolved), (ThreadKind::Lines, true));
    assert_eq!(first.place.as_ref().and_then(|place| place.line), Some(42));
    assert_eq!(first.lines.len(), 2);
    let text = &first.remarks[0].text;
    assert!(text.ends_with("```suggestion\nlet x = 1;\n```"), "{text:?}");
    assert!(!text.contains(['\u{1b}', '\u{202e}']), "{text:?}");
    assert_eq!(first.remarks[0].answer, Some(Answered::Resolved));
    assert_eq!(talk.threads[1].kind, ThreadKind::Conversation);
    assert!(!talk.is_cut);
}

/// Nobody would know whether the rest is settled.
#[tokio::test(start_paused = true)]
async fn a_thread_with_too_many_comments_is_a_doubt() {
    let mut long = thread(false, &[comment("1", &jonas(), EARLY)]);
    long["comments"]["totalCount"] = json!(60);
    let pr = read(with(&json!({"threads": [long.clone()]}))).await;
    assert_eq!(unproven(&pr), [Gap::MoreThanWeRead("comments".into())]);

    long["isResolved"] = json!(true);
    let pr = read(with(&json!({"threads": [long]}))).await;
    assert!(is_clean(&pr), "{:?}", pr.clean);
}

impl World {
    /// What was kept about the pull request 7 of `shop/pay`.
    fn talk(&self) -> Arc<Talk> {
        let at = ["repos", "shop", "pay", "pulls", "7", TALK];
        self.client.kept(&at, TALK).expect("it was read")
    }
}
