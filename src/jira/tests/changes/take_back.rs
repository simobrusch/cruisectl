//! Stories that go again right after they were created.

use uuid::Uuid;

use super::*;
use crate::domain::NewStory;

const MARK: Uuid = Uuid::from_u128(7);
const PATH: &str = "/rest/api/3/issue/PAY-5";
const CHANGED: &str = "Somebody has changed PAY-5 since it was created, so it stays. You can \
                       delete it in your browser.";

/// The story PAY-5 was just created here.
async fn created() -> Reader {
    let (reader, _) = Reader::once(Data::scrum()).await;
    let story = NewStory {
        project: "PAY".into(),
        kind: "Story".into(),
        title: "Pay by card".into(),
        text: "Text".into(),
        fields: [].into(),
        estimate: None,
        mark: MARK,
    };
    let made = reader.jira.create(&story).await.expect("created");
    assert_eq!(made.key, key(5));
    reader
}

fn deletions(reader: &Reader) -> usize {
    let seen = reader.fake.seen().into_iter();
    seen.filter(|x| x.method == "DELETE").count()
}

fn is_there(reader: &Reader) -> bool {
    reader
        .fake
        .edit(|data| data.issues.iter().any(|x| x.key == "PAY-5"))
}

#[tokio::test(start_paused = true)]
async fn an_untouched_story_goes_once_the_user_is_sure() {
    let reader = created().await;

    assert_eq!(reader.jira.take_back(&key(5), MARK, false).await, Ok(()));
    assert!(is_there(&reader) && deletions(&reader) == 0);

    assert_eq!(reader.jira.take_back(&key(5), MARK, true).await, Ok(()));
    assert!(!is_there(&reader));
    let seen = reader.fake.seen();
    let last = seen.last().expect("a request");
    assert_eq!((&*last.method, last.url.path()), ("DELETE", PATH));

    let again = reader.jira.take_back(&key(5), MARK, true).await;
    assert_eq!(again, refused("PAY-5 isn't in Jira any more."));
    assert_eq!(deletions(&reader), 1);
}

#[tokio::test(start_paused = true)]
async fn a_story_that_anybody_touched_stays() {
    let entry = |who: &str, at: &str| json!({"author": {"accountId": who}, "created": at});
    let late = "2026-12-23T11:00:00.000+0000";
    let changes: [fn(&mut Data); 5] = [
        |data| data.comment(5, vec![json!({"id": "1"})]),
        |data| data.set(5, "subtasks", json!([{"key": "PAY-6"}])),
        |data| data.set(5, "issuelinks", json!([{"id": "1"}])),
        |data| data.set(5, "attachment", json!([{"id": "1"}])),
        |data| data.set(5, "worklog", json!({"total": 1})),
    ];
    for change in changes {
        let reader = created().await;
        reader.fake.edit(change);
        assert_eq!(
            reader.jira.take_back(&key(5), MARK, true).await,
            refused(CHANGED)
        );
        assert_eq!(deletions(&reader), 0);
    }
    for (who, at) in [
        ("alex-1", Some(late)),
        ("lena-1", None),
        ("alex-1", Some("?")),
    ] {
        let reader = created().await;
        reader.fake.edit(|data| {
            let issue = data.issue(5);
            let at = at.map_or_else(|| issue.created.to_string(), String::from);
            issue.history = vec![entry(who, &at)];
        });
        let answer = reader.jira.take_back(&key(5), MARK, true).await;
        assert_eq!(answer, refused(CHANGED), "{who} {at:?}");
        assert_eq!(deletions(&reader), 0);
    }
}

/// Whatever Jira leaves out may hide what somebody did.
#[tokio::test(start_paused = true)]
async fn a_story_that_jira_doesnt_show_in_full_stays() {
    for name in ["comment", "worklog", "attachment", "subtasks", "issuelinks"] {
        for value in [Value::Null, json!({}), json!("?")] {
            let reader = created().await;
            reader.fake.edit(|data| data.set(5, name, value.clone()));
            let answer = reader.jira.take_back(&key(5), MARK, true).await;
            assert_eq!(answer, refused(CHANGED), "{name}: {value}");
            assert_eq!(deletions(&reader), 0);
        }
    }
}

#[tokio::test(start_paused = true)]
async fn a_change_a_few_seconds_later_is_one_even_if_it_is_our_own() {
    for (seconds, stays) in [(4, false), (10, true), (300, true)] {
        let reader = created().await;
        reader.fake.edit(|data| {
            let issue = data.issue(5);
            let at = later(&issue.created.to_string(), seconds);
            issue.history = vec![json!({"author": {"accountId": "alex-1"}, "created": at})];
        });
        let answer = reader.jira.take_back(&key(5), MARK, true).await;
        assert_eq!(answer.is_err(), stays, "after {seconds} s: {answer:?}");
    }
}

fn later(at: &str, seconds: i64) -> String {
    let at: jiff::Timestamp = at.parse().expect("a time");
    (at + jiff::SignedDuration::from_secs(seconds)).to_string()
}

/// Jira sends only the newest changes with a story.
#[tokio::test(start_paused = true)]
async fn a_log_of_changes_that_isnt_whole_counts_as_a_change() {
    let reader = created().await;
    reader.fake.edit(|data| data.issue(5).older_history = 1);

    let answer = reader.jira.take_back(&key(5), MARK, true).await;

    assert_eq!(answer, refused(CHANGED));
    assert_eq!(deletions(&reader), 0);
}

#[tokio::test(start_paused = true)]
async fn what_jira_noted_while_it_created_the_story_is_no_change() {
    let reader = created().await;
    reader.fake.edit(|data| {
        let issue = data.issue(5);
        let at = issue.created.to_string();
        issue.history = vec![json!({"author": {"accountId": "alex-1"}, "created": at})];
    });

    assert_eq!(reader.jira.take_back(&key(5), MARK, true).await, Ok(()));
}

#[tokio::test(start_paused = true)]
async fn only_the_story_with_our_mark_can_go() {
    let reader = created().await;
    let text = "PAY-5 isn't the story any more that cruisectl created, so it stays.";
    let other = Uuid::from_u128(8);
    assert_eq!(
        reader.jira.take_back(&key(5), other, true).await,
        refused(text)
    );
    let text = text.replace("PAY-5", "PAY-1");
    assert_eq!(
        reader.jira.take_back(&key(1), MARK, true).await,
        refused(&text)
    );
    assert_eq!(deletions(&reader), 0);
}

#[tokio::test(start_paused = true)]
async fn without_the_right_to_delete_nothing_is_sent() {
    let reader = created().await;
    reader.fake.edit(|data| data.denied.push("DELETE_ISSUES"));

    let answer = reader.jira.take_back(&key(5), MARK, true).await;

    let text = "Your account may not delete stories in this project, so PAY-5 stays. You can \
                change it in your browser.";
    assert_eq!(answer, refused(text));
    assert_eq!(deletions(&reader), 0);
}

#[tokio::test(start_paused = true)]
async fn a_lost_answer_to_a_deletion_is_unknown_and_nothing_is_sent_again() {
    for loss in [Loss::BeforeIt, Loss::AfterIt] {
        let reader = created().await;
        reader.fake.edit(|data| data.writes.loss = Some(loss));

        let answer = reader.jira.take_back(&key(5), MARK, true).await;

        assert!(matches!(answer, Err(PortError::NoAnswer(_))), "{answer:?}");
        assert_eq!(deletions(&reader), 1);
    }
}
