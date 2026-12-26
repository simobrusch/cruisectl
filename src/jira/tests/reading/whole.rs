//! Reading everything about one story.

use super::*;
use crate::domain::{Attachment, Block, Linked, Span, StoryDetails, StoryKey};
use crate::jira::refused;
use crate::ports::LoginProblem;

const THREAD: &str = "/rest/api/3/issue/PAY-1/comment";

fn paragraph(text: &str) -> Value {
    json!({"type": "paragraph", "content": [{"type": "text", "text": text}]})
}

fn document(text: &str) -> Value {
    json!({"type": "doc", "version": 1, "content": [paragraph(text)]})
}

fn block(text: &str) -> Block {
    Block::Paragraph(vec![Span {
        text: text.into(),
        ..Span::default()
    }])
}

fn comment(number: u64) -> Value {
    json!({
        "id": number.to_string(),
        "author": {"accountId": "kim-1", "displayName": "Kim"},
        "created": "2026-12-21T10:00:00.000+0100",
        "body": document(&format!("Comment {number}")),
    })
}

fn texts(details: &StoryDetails) -> Vec<Block> {
    let comments = details.comments.iter();
    comments.flat_map(|comment| comment.text.clone()).collect()
}

async fn read(data: Data) -> (Reader, Result<StoryDetails, PortError>) {
    read_again(data, None).await
}

/// For someone who has this many comments already.
async fn read_again(data: Data, known: Option<u64>) -> (Reader, Result<StoryDetails, PortError>) {
    let reader = Reader::new(data);
    let key = StoryKey("PAY-1".into());
    let details = reader.jira.details(&key, known).await;
    (reader, details)
}

/// A story with a description and `count` comments.
fn discussed(count: u64) -> Data {
    let mut data = Data::scrum();
    data.set(1, "description", document("Pay by card."));
    data.comment(1, (1..=count).map(comment).collect());
    data
}

fn pages(reader: &Reader) -> usize {
    let seen = reader.fake.seen();
    seen.iter().filter(|x| x.url.path() == THREAD).count()
}

fn other(key: &str, title: &str) -> Value {
    json!({"id": "1", "key": key, "fields": {"summary": title, "status": {"name": "To Do"}}})
}

#[tokio::test(start_paused = true)]
async fn a_whole_story_is_read() {
    let mut data = Data::scrum();
    data.set(
        1,
        "description",
        json!({"type": "doc", "content": [
            paragraph("Pay by card."),
            {"type": "heading", "attrs": {"level": 2},
             "content": [{"type": "text", "text": "Acceptance criteria"}]},
            {"type": "bulletList", "content": [
                {"type": "listItem", "content": [paragraph("Visa works")]}]},
        ]}),
    );
    data.set(1, "subtasks", json!([other("PAY-9", "Ask the bank")]));
    let kind = json!({"name": "Blocks", "inward": "is blocked by", "outward": "blocks"});
    data.set(
        1,
        "issuelinks",
        json!([
            {"id": "1", "type": kind, "outwardIssue": other("PAY-2", "Refunds")},
            {"id": "2", "type": kind, "inwardIssue": other("WEB-5", "Form")},
        ]),
    );
    data.set(
        1,
        "attachment",
        json!([{"filename": "form.png", "size": 2048}]),
    );
    data.comment(1, vec![comment(1), comment(2)]);

    let (_reader, read) = read(data).await;

    let read = read.expect("a story");
    assert_eq!(read.key, StoryKey("PAY-1".into()));
    assert_eq!(read.url, format!("https://{SITE}/browse/PAY-1"));
    assert_eq!(read.description[0], block("Pay by card."));
    assert_eq!(read.criteria, ["Visa works"]);
    let linked = |relation: &str, key: &str, title: &str| Linked {
        relation: relation.into(),
        key: StoryKey(key.into()),
        title: title.into(),
        status: "To Do".into(),
    };
    assert_eq!(read.subtasks, [linked("", "PAY-9", "Ask the bank")]);
    let links = [
        linked("blocks", "PAY-2", "Refunds"),
        linked("is blocked by", "WEB-5", "Form"),
    ];
    assert_eq!(read.links, links);
    assert_eq!((read.comment_total, &read.comments_problem), (2, &None));
    let picture = Attachment {
        name: "form.png".into(),
        size: 2048,
    };
    assert_eq!(read.attachments, [picture]);
    assert_eq!(texts(&read), [block("Comment 1"), block("Comment 2")]);
    let first = &read.comments[0];
    assert_eq!((&*first.author.id, &*first.author.name), ("kim-1", "Kim"));
    assert_eq!(first.at.to_string(), "2026-12-21T09:00:00Z");
    assert_eq!(read.older_comments, 0);
}

#[tokio::test(start_paused = true)]
async fn a_story_without_anything_is_empty() {
    let (_reader, read) = read(Data::scrum()).await;

    let read = read.expect("a story");
    assert_eq!((read.description, read.criteria), (vec![], vec![]));
    assert_eq!((read.comments, read.links), (vec![], vec![]));
    assert_eq!((read.subtasks, read.attachments), (vec![], vec![]));
}

#[tokio::test(start_paused = true)]
async fn only_the_newest_thousand_comments_are_read() {
    for (count, page, older) in [(1000, 100, 0), (1203, 70, 203)] {
        let mut data = Data::scrum();
        data.page = page;
        data.comment(1, (1..=count).map(comment).collect());

        let (reader, read) = read(data).await;

        let read = read.expect("a story");
        assert_eq!((read.comments.len(), read.older_comments), (1000, older));
        let texts = texts(&read);
        assert_eq!(texts[0], block(&format!("Comment {}", older + 1)));
        assert_eq!(texts[999], block(&format!("Comment {count}")));
        assert_eq!(read.comment_total, count);
        assert_eq!(pages(&reader), 1000_usize.div_ceil(page));
    }
}

/// Everything again would be up to ten pages every 20 seconds.
#[tokio::test(start_paused = true)]
async fn the_newest_page_is_enough_while_the_number_stays_the_same() {
    for (known, count, asked) in [(250, 100, 1), (249, 250, 3), (251, 250, 3)] {
        let (reader, read) = read_again(discussed(250), Some(known)).await;

        let read = read.expect("a story");
        assert_eq!(read.comments.len(), count, "{known}");
        assert_eq!(texts(&read).pop(), Some(block("Comment 250")));
        assert_eq!(read.older_comments, 250 - count as u64);
        assert_eq!(read.comment_total, 250);
        assert_eq!(pages(&reader), asked, "{known}");
    }
}

#[tokio::test(start_paused = true)]
async fn comments_that_fail_do_not_hide_the_story() {
    let odd = Reply::text(200, "[]");
    for (reply, why) in [
        (
            Reply::error(500, "Broken."),
            "Jira has a problem (error 500).",
        ),
        (odd, "Jira's answer has an unexpected form."),
        (Reply::text(200, "").cut(), "Jira"),
        (
            named("x").after(Duration::from_secs(60)),
            "Jira didn't answer in time.",
        ),
    ] {
        let mut data = discussed(3);
        data.broken.insert(THREAD.into(), reply);
        let start = tokio::time::Instant::now();

        let read = read(data).await.1.expect("a story");

        assert_eq!(read.description, [block("Pay by card.")]);
        assert_eq!((read.comments, read.older_comments), (vec![], 0));
        let problem = read.comments_problem.expect("a problem");
        assert!(problem.contains(why), "{problem}");
        assert!(start.elapsed() < Duration::from_secs(13));
    }
}

/// The engine gives up after 20 seconds, and then nothing would be left.
#[tokio::test(start_paused = true)]
async fn a_slow_page_leaves_the_newer_comments() {
    let mut data = discussed(5);
    let first = json!({"comments": [comment(5), comment(4)], "total": 5});
    let second = json!({"comments": [comment(3)], "total": 5});
    let slow = |page| Reply::json(200, page).after(Duration::from_secs(7));
    for reply in [slow(&first), slow(&second)] {
        data.once(THREAD, reply);
    }
    let start = tokio::time::Instant::now();

    let (_reader, read) = read(data).await;

    assert_eq!(start.elapsed().as_secs(), 12);
    let read = read.expect("a story");
    assert_eq!(texts(&read), [4, 5].map(|n| block(&format!("Comment {n}"))));
    assert_eq!((read.older_comments, read.comment_total), (3, 5));
    let why = "Jira didn't answer in time.";
    assert_eq!(read.comments_problem.as_deref(), Some(why));
}

#[tokio::test(start_paused = true)]
async fn a_login_that_is_rejected_on_a_later_page_is_no_missing_comment() {
    let mut data = discussed(5);
    let first = json!({"comments": [comment(5)], "total": 5});
    data.once(THREAD, Reply::json(200, &first));
    data.once(THREAD, Reply::text(401, ""));

    let expected = refused(LoginProblem::Rejected);
    assert_eq!(read(data).await.1, Err(expected));
}

/// A comment that is added meanwhile moves the others to the next page.
#[tokio::test(start_paused = true)]
async fn no_comment_is_there_twice() {
    let mut data = Data::scrum();
    data.comment(1, vec![comment(1), comment(2), comment(3)]);
    let first = json!({"comments": [comment(3), comment(2)], "total": 3});
    let second = json!({"comments": [comment(2), comment(1)], "total": 4});
    data.once(THREAD, Reply::json(200, &first));
    data.once(THREAD, Reply::json(200, &second));

    let (_reader, read) = read(data).await;

    let expected = [1, 2, 3].map(|n| block(&format!("Comment {n}")));
    let read = read.expect("a story");
    assert_eq!((texts(&read), read.older_comments), (expected.into(), 0));
}

/// The engine can only send a story of a limited size.
#[tokio::test(start_paused = true)]
async fn very_long_comments_leave_out_the_older_ones() {
    let mut data = Data::scrum();
    data.page = 10;
    let long = |number: u64| {
        let mut comment = comment(number);
        comment["body"] = document(&format!("{number} {}", "x".repeat(900_000)));
        comment
    };
    data.comment(1, (1..=20).map(long).collect());

    let (_reader, read) = read(data).await;

    let read = read.expect("a story");
    let size = serde_json::to_vec(&read).expect("JSON").len();
    assert!(size < crate::protocol::MAX_FRAME, "{size}");
    assert!((5..20).contains(&read.comments.len()));
    let count = u64::try_from(read.comments.len()).expect("few");
    assert_eq!(read.older_comments, 20 - count);
    let last = texts(&read).pop();
    let Some(Block::Paragraph(spans)) = last else {
        panic!("a paragraph");
    };
    assert!(spans[0].text.starts_with("20 "));
}

#[tokio::test(start_paused = true)]
async fn odd_parts_do_not_hide_the_rest() {
    let mut data = Data::scrum();
    data.set(1, "description", json!(7));
    data.set(1, "subtasks", json!("none"));
    data.set(
        1,
        "issuelinks",
        json!([
            null,
            {"type": {"outward": "bl\u{1b}[31mocks"}, "outwardIssue": {"key": "PAY-2\n"}},
            {"type": {}},
        ]),
    );
    data.set(
        1,
        "attachment",
        json!([{"size": -1}, {"filename": "a\u{202e}b\u{7}"}]),
    );
    let odd = json!({"author": null, "created": "soon", "body": {"type": "doc", "content": [
        {"type": "from-the-future"}, paragraph("Still here")]}});
    data.comment(1, vec![json!(null), odd, comment(3)]);

    let (_reader, read) = read(data).await;

    let read = read.expect("a story");
    let link = &read.links[0];
    assert_eq!((read.links.len(), &*link.relation), (1, "bl[31mocks"));
    assert_eq!((&*link.key.0, &*link.title), ("PAY-2", "(no title)"));
    assert_eq!(link.status, "Unknown");
    let names: Vec<_> = read
        .attachments
        .iter()
        .map(|x| (&*x.name, x.size))
        .collect();
    assert_eq!(names, [("(no name)", 0), ("ab", 0)]);
    assert_eq!(read.comments.len(), 3);
    assert_eq!(read.comments[1].author.name, "Unknown");
    assert!(texts(&read).contains(&block("Still here")));
    assert!(texts(&read).contains(&block("Comment 3")));
}

#[tokio::test(start_paused = true)]
async fn failures_say_why() {
    let mut gone = Data::scrum();
    gone.remove(1);
    let text = "Issue does not exist or you do not have permission to see it.";
    assert_eq!(read(gone).await.1, Err(PortError::Refused(text.into())));

    for path in ["/rest/api/3/issue/PAY-1", THREAD] {
        let mut data = Data::scrum();
        data.broken.insert(path.into(), Reply::text(401, ""));
        let expected = refused(LoginProblem::Rejected);
        assert_eq!(read(data).await.1, Err(expected), "{path}");
    }
    let mut data = Data::scrum();
    let path = "/rest/api/3/issue/PAY-1";
    data.broken.insert(path.into(), Reply::text(200, "[]"));
    assert!(matches!(read(data).await.1, Err(PortError::Other(_))));
}

#[tokio::test(start_paused = true)]
async fn it_waits_while_jira_is_busy() {
    let mut data = Data::scrum();
    data.comment(1, vec![comment(1)]);
    data.once(THREAD, Reply::text(429, "").header("Retry-After", "2"));

    let (_reader, read) = read(data).await;

    assert_eq!(read.expect("a story").comments.len(), 1);
}

/// The key becomes a part of the address.
#[tokio::test(start_paused = true)]
async fn nothing_is_sent_for_an_odd_key() {
    let reader = Reader::new(Data::scrum());
    for key in ["", "..", "PAY-1/comment", "PAY-1?x", "PAY 1", "PÄY-1"] {
        let read = reader.jira.details(&StoryKey(key.into()), None).await;
        assert!(matches!(read, Err(PortError::Refused(_))), "{key}");
    }
    assert_eq!(reader.fake.seen().len(), 0);
}

#[tokio::test(start_paused = true)]
async fn the_time_of_the_last_change_is_the_same_on_the_board_and_in_the_story() {
    let (reader, board) = Reader::with(Data::scrum()).await;
    let read_story = async || {
        let details = reader.jira.details(&StoryKey("PAY-1".into()), None).await;
        details.expect("a story").updated
    };
    let first = find(&board, "10001").updated;
    assert!(first.is_some());
    assert_eq!(read_story().await, first);

    advance(Duration::from_secs(100)).await;
    reader
        .fake
        .edit(|data| data.set(1, "summary", json!("Pay by card")));

    let later = reader.next().await.data.expect("news");
    assert!(find(&later, "10001").updated > first);
    assert_eq!(read_story().await, find(&later, "10001").updated);
}

#[tokio::test(start_paused = true)]
async fn an_odd_time_is_no_time() {
    let mut data = Data::scrum();
    data.set(1, "description", document("Pay by card."));
    let odd = json!({"id": "10001", "key": "PAY-1", "fields": {"updated": "yesterday"}});
    data.once("/rest/api/3/issue/PAY-1", Reply::json(200, &odd));

    let (_, details) = read(data).await;

    assert_eq!(details.expect("a story").updated, None);
}
