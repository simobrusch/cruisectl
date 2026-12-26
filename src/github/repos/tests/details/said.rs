//! Comments and reviews, and who still waits for an answer.

use std::slice;

use super::*;
use crate::domain::{
    Answered, Content, CopilotReview, PrId, RemarkKind, Repeat, RowKind, Subject, Talk, Thread,
    ThreadHead, ThreadId, ThreadKind, ThreadRights,
};
use crate::github::fake::Reply;
use jiff::Timestamp;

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
        "originalStartLine": null,
        "diffSide": "RIGHT",
        "startDiffSide": null,
        "subjectType": "LINE",
        "viewerCanReply": true,
        "viewerCanResolve": !is_resolved,
        "viewerCanUnresolve": is_resolved,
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
    assert!(world.talk().await.has_pending_review);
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

/// The lists have no texts, so these are read once somebody opens them.
#[tokio::test(start_paused = true)]
async fn all_three_kinds_are_shown() {
    let odd = "Look \u{1b}[31mhere\u{202e}\n\n```suggestion\nlet x = 1;\n```";
    let mut said = comment("1", &robot(), EARLY);
    said["body"] = json!(odd);
    said["diffHunk"] = json!("@@ -40,2 +40,2 @@ fn retry() {\n-let y = 0;\n+let y = 1;");
    let threads = [thread(true, &[said])];
    let comments = [comment("2", &jonas(), LATE)];
    let reviews = [review("3", &jonas(), "COMMENTED", LATE, "Nearly there.")];
    let lists = json!({"threads": threads, "comments": comments, "reviews": reviews});

    let talk = world(with(&lists)).await.talk().await;

    let kinds = talk.threads.iter().map(|thread| thread.kind);
    let kinds: Vec<_> = kinds.collect();
    let expected = [
        ThreadKind::Lines,
        ThreadKind::Conversation,
        ThreadKind::Review,
    ];
    assert_eq!(kinds, expected);
    let first = &talk.threads[0];
    assert!(first.is_resolved);
    assert_eq!(first.place.as_ref().and_then(|place| place.line), Some(42));
    let kinds: Vec<_> = first.lines.iter().map(|row| row.kind).collect();
    assert_eq!(kinds, [RowKind::Removed, RowKind::Added]);
    let text = &first.remarks[0].text;
    assert!(text.ends_with("```suggestion\nlet x = 1;\n```"), "{text:?}");
    assert!(!text.contains(['\u{1b}', '\u{202e}']), "{text:?}");
    assert_eq!(first.remarks[0].answer, Some(Answered::Resolved));
    let is_ai: Vec<_> = talk.threads.iter().map(|x| x.remarks[0].from_ai).collect();
    assert_eq!(is_ai, [true, false, false]);
    let open: Vec<_> = talk.threads.iter().map(|x| x.remarks[0].open).collect();
    assert_eq!(open, [false, true, true]);
    assert!(!talk.is_cut);
}

/// Each look asks GitHub, or an answer would only show after the next round.
#[tokio::test(start_paused = true)]
async fn a_new_answer_shows_at_the_next_look() {
    let ask = comment("1", &jonas(), EARLY);
    let world = world(with(
        &json!({"threads": [thread(false, slice::from_ref(&ask))]}),
    ))
    .await;
    assert_eq!(world.talk().await.threads[0].remarks.len(), 1);

    let answer = comment("2", &lena(), LATE);
    world.put(
        PAY,
        with(&json!({"threads": [thread(false, &[ask, answer])]})),
    );

    assert_eq!(world.talk().await.threads[0].remarks.len(), 2);
}

#[tokio::test(start_paused = true)]
async fn a_talk_knows_its_lines_and_what_the_user_may_do() {
    let of = async |changes: &[(&str, Value)]| -> Thread {
        let mut thread = thread(false, &[comment("1", &jonas(), EARLY)]);
        for (name, value) in changes {
            thread[*name] = value.clone();
        }
        let world = world(with(&json!({"threads": [thread]}))).await;
        world.talk().await.threads.remove(0)
    };

    let one = of(&[]).await;
    assert_eq!(one.about, Some((40, 40)));
    let expected = ThreadRights {
        reply: true,
        resolve: true,
        reopen: false,
    };
    assert_eq!(one.can, expected);
    let several = ("originalStartLine", json!(38));
    assert_eq!(of(&[several]).await.about, Some((38, 40)));
    for unknown in [
        ("diffSide", json!("LEFT")),
        ("startDiffSide", json!("LEFT")),
        ("subjectType", json!("FILE")),
        ("originalLine", json!(null)),
    ] {
        assert_eq!(
            of(slice::from_ref(&unknown)).await.about,
            None,
            "{unknown:?}"
        );
    }
}

#[tokio::test(start_paused = true)]
async fn a_long_talk_is_read_to_its_end() {
    let comments = (1..=130).map(|id| comment(&id.to_string(), &jonas(), EARLY));
    let comments: Vec<_> = comments.collect();
    let talk = world(with(&json!({"comments": comments})))
        .await
        .talk()
        .await;
    assert_eq!((talk.threads.len(), talk.is_cut), (130, false));

    let hidden = json!({"totalCount": 3, "nodes": [comment("1", &jonas(), EARLY)]});
    let talk = world(with(&json!({"comments": hidden}))).await.talk().await;
    assert!(talk.is_cut);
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

#[tokio::test(start_paused = true)]
async fn a_changed_text_is_told_apart_from_the_old_one() {
    let mut threads = vec![thread(false, &[comment("1", &copilot(), EARLY)])];
    let mut below = comment("2", &copilot(), EARLY);
    let mut text = review("3", &jonas(), "COMMENTED", EARLY, "Almost there.");
    let talk_and_heads = async |lists: &Value| {
        let world = world(with(lists)).await;
        let pr = only(world.fetch(&whole()).await);
        let heads = pr.remarks.expect("remarks").into_iter();
        let heads: Vec<_> = heads.map(|head| head.edited).collect();
        let talk = world.talk().await.threads.into_iter();
        let remarks = talk.flat_map(|thread| thread.remarks);
        let remarks: Vec<_> = remarks.map(|remark| remark.edited).collect();
        assert_eq!(heads, remarks);
        heads
    };
    let lists = json!({"threads": threads, "comments": [below], "reviews": [text]});
    assert_eq!(talk_and_heads(&lists).await, [None; 3]);

    threads[0]["comments"]["nodes"][0]["lastEditedAt"] = json!(LATE);
    below["lastEditedAt"] = json!(LATE);
    text["lastEditedAt"] = json!(LATE);
    let lists = json!({"threads": threads, "comments": [below], "reviews": [text]});
    let late: Timestamp = LATE.parse().expect("a time");
    assert_eq!(talk_and_heads(&lists).await, [Some(late); 3]);
}

/// The engine compares it with what it knew.
#[tokio::test(start_paused = true)]
async fn a_remark_about_lines_names_its_thread() {
    for is_resolved in [true, false] {
        let threads = [thread(is_resolved, &[comment("1", &copilot(), EARLY)])];
        let below = [comment("2", &jonas(), LATE)];
        let pr = read(with(&json!({"threads": threads, "comments": below}))).await;

        let heads = pr.remarks.expect("remarks").into_iter();
        let threads: Vec<_> = heads.map(|head| head.thread).collect();
        let its = ThreadHead {
            id: ThreadId("PRRT_1".into()),
            is_resolved,
        };
        assert_eq!(threads, [Some(its), None]);
    }
}

/// Copilot forgets what became of its earlier comments, and says them again.
#[tokio::test(start_paused = true)]
async fn a_comment_that_comes_again_names_the_old_one() {
    let old = thread(true, &[comment("1", &copilot(), EARLY)]);
    let new = thread(false, &[comment("2", &copilot(), LATE)]);
    let mut elsewhere = new.clone();
    elsewhere["line"] = json!(43);
    for (new, expected) in [(new, vec![("2", vec!["1"])]), (elsewhere, vec![])] {
        let pr = read(with(&json!({"threads": [old, new]}))).await;

        let repeats: Vec<_> = pr.repeats.iter().map(names).collect();
        assert_eq!(repeats, expected);
        assert_eq!(
            flaws(&pr),
            [open_remark("2")],
            "only the user has an answer"
        );
    }
}

fn names(repeat: &Repeat) -> (&str, Vec<&str>) {
    let of = repeat.of.iter().map(|old| old.id.0.as_str());
    (&repeat.remark.id.0, of.collect())
}

/// All that the loop has to know about it.
#[tokio::test(start_paused = true)]
async fn what_became_of_the_review_by_copilot_is_known() {
    let says = |text: &str| {
        let mut review = overview();
        review["body"] = json!(text);
        review
    };
    let unable = "Copilot was unable to review this pull request";
    let no_file = "Copilot wasn't able to review any files in this pull request.";
    let mut old = overview();
    old["commit"]["oid"] = json!("a0");
    let mut without_effort = says(unable);
    without_effort["copilotCodeReviewEffort"] = Value::Null;
    let of_colleague = review(
        "PRR_2",
        &person(105, "copilot-fan"),
        "COMMENTED",
        LATE,
        "Nice.",
    );
    for (reviews, expected) in [
        (vec![], CopilotReview::None),
        (vec![overview()], CopilotReview::Finished),
        (vec![old], CopilotReview::Old),
        (vec![says(unable)], CopilotReview::Refused(unable.into())),
        (vec![without_effort], CopilotReview::Refused(unable.into())),
        (vec![says(no_file)], CopilotReview::Refused(no_file.into())),
        (
            vec![says("Hello.")],
            CopilotReview::Unclear("Hello.".into()),
        ),
        (vec![of_colleague.clone()], CopilotReview::None),
        (vec![overview(), of_colleague], CopilotReview::Finished),
    ] {
        let pr = read(with(&json!({"reviews": reviews}))).await;
        assert_eq!(pr.copilot_review(), expected);
    }

    // It was asked once more.
    let mut again = with(&json!({"reviews": [overview()]}));
    again["reviewRequests"] = json!({"totalCount": 1, "nodes": [
        {"asCodeOwner": false, "requestedReviewer": copilot()},
    ]});
    assert_eq!(read(again).await.copilot_review(), CopilotReview::Waiting);

    // GitHub says who is a person.
    let mut similar = with(&json!({"reviews": []}));
    similar["reviewRequests"] = json!({"totalCount": 1, "nodes": [
        {"asCodeOwner": false, "requestedReviewer": person(105, "copilot-pull-request-reviewer1")},
    ]});
    assert_eq!(read(similar).await.copilot_review(), CopilotReview::None);
}

/// If a repo lets Copilot approve, GitHub dismisses that with the next push, and Copilot
/// looks again. Another request would cost once more.
#[tokio::test(start_paused = true)]
async fn what_copilot_says_after_an_approval_counts() {
    let by_copilot = |state: &str, commit: &str, at: &str| {
        let mut review = overview();
        review["state"] = json!(state);
        review["commit"]["oid"] = json!(commit);
        review["submittedAt"] = json!(at);
        review
    };
    let approved = |at: &str| by_copilot("APPROVED", "a1", at);
    let dismissed = by_copilot("DISMISSED", "a0", EARLY);
    let standing = by_copilot("APPROVED", "a0", EARLY);
    let looked = by_copilot("COMMENTED", "a1", LATE);
    let unable = "Copilot was unable to review this pull request";
    let mut refused = looked.clone();
    refused["body"] = json!(unable);
    let refused = (refused, CopilotReview::Refused(unable.into()));
    let finished = |review: Value| (review, CopilotReview::Finished);

    for old in [&dismissed, &standing] {
        for (new, expected) in [
            finished(looked.clone()),
            finished(approved(LATE)),
            refused.clone(),
        ] {
            // Nothing says whether the short list has dismissed ones.
            for short in [vec![], vec![old.clone()]] {
                let mut pr = with(&json!({"reviews": [old, new]}));
                let count = short.len();
                pr["latestOpinionatedReviews"] = json!({"totalCount": count, "nodes": short});
                let pr = read(pr).await;
                assert_eq!(pr.copilot_review(), expected, "{old} {new}");
                let of_copilot = pr.reviewers.iter().filter(|x| x.ai.is_some());
                assert_eq!(of_copilot.count(), 1, "{:?}", pr.reviewers);
            }
        }
    }

    let mut only = with(&json!({"reviews": [approved(LATE)]}));
    only["latestOpinionatedReviews"] = json!({"totalCount": 1, "nodes": [approved(LATE)]});
    let only = read(only).await;
    assert_eq!(only.copilot_review(), CopilotReview::Finished);
    assert_eq!(only.reviewers[0].verdict, Verdict::Approved);
    let mut only = with(&json!({"reviews": [standing]}));
    only["latestOpinionatedReviews"] = json!({"totalCount": 1, "nodes": [standing]});
    assert_eq!(read(only).await.copilot_review(), CopilotReview::Old);
}

/// GitHub marks a review by Copilot, and the bot can also write something else.
#[tokio::test(start_paused = true)]
async fn only_a_marked_review_is_one_by_copilot() {
    let looked = overview();
    let later = "2026-12-23T09:30:00Z";
    let other = review("PRR_2", &copilot(), "COMMENTED", later, "Hello.");
    let pr = read(with(&json!({"reviews": [looked, other]}))).await;
    assert_eq!(pr.copilot_review(), CopilotReview::Finished);
}

/// Of very many reviews, the newest can be missing in the long list.
#[tokio::test(start_paused = true)]
async fn what_others_ask_for_counts_more_than_their_older_comment() {
    for who in [jonas(), robot(), similar_app()] {
        let comment = review("PRR_1", &who, "COMMENTED", EARLY, "Nice.");
        let wish = review("PRR_2", &who, "CHANGES_REQUESTED", LATE, "Test it.");
        let mut pr = with(&json!({"reviews": [comment]}));
        pr["latestOpinionatedReviews"] = json!({"totalCount": 1, "nodes": [wish]});
        let verdicts: Vec<_> = read(pr).await.reviewers.iter().map(|x| x.verdict).collect();
        assert_eq!(verdicts, [Verdict::ChangesRequested], "{who}");
    }
}

fn similar_app() -> Value {
    json!({
        "__typename": "Bot", "databaseId": 902, "login": "copilot-pull-request-reviewer-pro",
    })
}

/// Neither what it says nor that it is asked is about Copilot.
#[tokio::test(start_paused = true)]
async fn an_app_with_a_similar_name_is_not_copilot() {
    let of_app = |at| review("PRR_9", &similar_app(), "COMMENTED", at, "Nice.");
    let asked = json!({"totalCount": 1, "nodes": [
        {"asCodeOwner": false, "requestedReviewer": similar_app()},
    ]});
    let nobody = json!({"totalCount": 0, "nodes": []});
    let mut early = overview();
    early["submittedAt"] = json!("2026-12-23T07:00:00Z");
    for (reviews, asked, expected) in [
        (vec![of_app(LATE)], &nobody, CopilotReview::None),
        (
            vec![of_app(EARLY), overview()],
            &nobody,
            CopilotReview::Finished,
        ),
        (vec![early, of_app(LATE)], &nobody, CopilotReview::Finished),
        (vec![overview()], &asked, CopilotReview::Finished),
    ] {
        let mut pr = with(&json!({"reviews": reviews}));
        pr["reviewRequests"] = asked.clone();
        assert_eq!(read(pr).await.copilot_review(), expected);
    }
}

/// The login may not read the names of teams, and that stays so.
#[tokio::test(start_paused = true)]
async fn a_team_without_a_name_hides_no_review_by_copilot() {
    for kind in ["Team", "EnterpriseTeam"] {
        let mut pr = with(&json!({"reviews": [overview()]}));
        pr["reviewRequests"] = json!({"totalCount": 1, "nodes": [
            {"asCodeOwner": true, "requestedReviewer": {"__typename": kind}},
        ]});
        let pr = read(pr).await;
        assert_eq!(pr.copilot_review(), CopilotReview::Finished, "{kind}");
        assert!(!is_clean(&pr), "{kind}");
    }
}

/// The token may not read the checks, and that stays so.
#[tokio::test(start_paused = true)]
async fn checks_that_nobody_may_read_hide_no_review() {
    for (reviews, expected) in [
        (vec![overview()], CopilotReview::Finished),
        (vec![], CopilotReview::None),
    ] {
        let world = world(with(&json!({"reviews": reviews}))).await;
        let mut answer = world.edit(|shop| shop.answer_in_full(7));
        let at = "/repository/pullRequest/newest/nodes/0/commit";
        answer.pointer_mut(at).expect("a commit")["statusCheckRollup"] = Value::Null;
        let path = "repository.pullRequest.newest.nodes.0.commit.statusCheckRollup";
        let reply = Reply::graph(&answer, &[("FORBIDDEN", path)]);
        world.edit(|shop| shop.whole = Some(reply));

        let pr = only(world.fetch(&whole()).await);

        assert!(pr.clean.gaps().contains(&Gap::ChecksNotReadable));
        assert_eq!(pr.copilot_review(), expected);
    }
}

#[tokio::test(start_paused = true)]
async fn refused_comments_are_not_taken_for_too_many() {
    let ask = thread(false, &[comment("1", &jonas(), LATE)]);
    let world = world(with(&json!({"threads": [ask]}))).await;
    let data = json!({"repository": {"pullRequest": {
        "headRefOid": "a1", "author": null, "reviewRequests": null,
        "threads": null, "comments": null, "reviews": null,
    }}});
    let path = "repository.pullRequest.threads";
    let refused = Reply::graph(&data, &[("FORBIDDEN", path)]);
    world.edit(|shop| shop.whole = Some(refused));

    let talk = world.talk().await;

    assert_eq!((talk.is_cut, talk.is_refused), (true, true));
    assert_eq!(talk.threads, []);
}

/// Up to as many as somebody still reads.
#[tokio::test(start_paused = true)]
async fn all_lines_that_a_comment_is_about_are_there() {
    for (count, expected) in [(1, 20), (25, 25), (30, 30), (40, 30)] {
        let mut ask = comment("1", &jonas(), EARLY);
        let lines: Vec<_> = (1..=60).map(|line| format!("+line {line}")).collect();
        ask["diffHunk"] = json!(format!("@@ -0,0 +1,60 @@\n{}", lines.join("\n")));
        let mut about = thread(false, &[ask]);
        about["originalLine"] = json!(60);
        about["originalStartLine"] = json!(61 - count);
        let world = world(with(&json!({"threads": [about]}))).await;

        let lines = world.talk().await.threads.remove(0).lines;

        assert_eq!(lines.len(), expected, "about {count}");
        assert_eq!(lines.last().and_then(|row| row.new), Some(60));
    }
}

/// A mark in the text would look like a part of it.
#[tokio::test(start_paused = true)]
async fn a_text_that_goes_on_says_so_beside_it() {
    for (count, is_cut) in [(100, false), (101, true)] {
        let mut ask = comment("1", &jonas(), EARLY);
        ask["body"] = json!(vec!["let a = 1;"; count].join("\n"));
        let world = world(with(&json!({"comments": [ask]}))).await;

        let remark = world.talk().await.threads.remove(0).remarks.remove(0);

        assert_eq!(remark.is_cut, is_cut);
        assert_eq!(remark.text, vec!["let a = 1;"; 100].join("\n"));
    }
}

impl World {
    /// What was said about the pull request 7 of `shop/pay`.
    async fn talk(&self) -> Talk {
        let at = Subject::Talk(PrId {
            repo: PAY.into(),
            number: 7,
        });
        match self.cloud.look(&at).await {
            Ok(Content::Talk(talk)) => talk,
            other => panic!("{other:?}"),
        }
    }
}
