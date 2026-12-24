//! Comments and logged time.

mod rules;

use std::time::Duration;

use jiff::tz::{TimeZone, offset};
use jiff::{Timestamp, ZonedDateTime, civil::date};
use uuid::Uuid;

use super::*;
use crate::domain::{Audience, AudienceKind, Person, PostKind, WorkDay, work_minutes};
use crate::jira::fake::posts::{comment, doc};
use crate::ports::{
    CommentEdit, LostPost, NewComment, NewPost, NotPosted, OpenedComment, Posted, WorkEntry,
};

const COMMENTS: &str = "/rest/api/3/issue/PAY-1/comment";
const WORK: &str = "/rest/api/3/issue/PAY-1/worklog";
const MARK: Uuid = Uuid::from_u128(7);

fn staff() -> Audience {
    Audience {
        kind: AudienceKind::Group,
        id: Some("7f1a".into()),
        name: "staff".into(),
    }
}

/// A comment of Priya that only the staff sees, and one of the user.
fn talked() -> Data {
    let mut data = Data::scrum();
    let mut limited = comment("501", "priya-1", "Is it fast?");
    limited["visibility"] = json!({"type": "group", "identifier": "7f1a", "value": "staff"});
    data.comment(1, vec![limited, comment("502", "alex-1", "Soon.")]);
    data
}

fn new() -> NewComment {
    NewComment {
        key: key(1),
        mark: MARK,
        text: "It *is*.".into(),
        people: Vec::new(),
        answers: None,
        audience: None,
    }
}

fn answer() -> NewComment {
    NewComment {
        answers: Some("501".into()),
        audience: Some(staff()),
        ..new()
    }
}

fn edit() -> CommentEdit {
    CommentEdit {
        key: key(1),
        comment: "502".into(),
        mark: MARK,
        text: "Now.".into(),
        people: Vec::new(),
        audience: None,
        opened: doc("Soon."),
    }
}

fn begun() -> ZonedDateTime {
    let zone = TimeZone::fixed(offset(1));
    let at = date(2026, 12, 22).at(14, 5, 0, 0).to_zoned_datetime(zone);
    at.expect("a time")
}

fn work() -> WorkEntry {
    WorkEntry {
        key: key(1),
        mark: MARK,
        minutes: 90,
        started: begun(),
        text: String::new(),
        people: Vec::new(),
    }
}

const THERE: Result<Option<Posted>, PortError> = Ok(Some(Posted::AsSaid));

fn lost(kind: PostKind, since: Timestamp) -> LostPost {
    LostPost {
        key: key(1),
        started: (kind == PostKind::Time).then(|| begun().timestamp()),
        kind,
        mark: MARK,
        since,
        audience: None,
    }
}

impl Reader {
    async fn add(&self, new: NewComment) -> Result<Posted, NotPosted> {
        self.jira.post(&NewPost::Comment(new)).await
    }

    async fn change(&self, edit: CommentEdit) -> Result<Posted, NotPosted> {
        self.jira.post(&NewPost::Edit(edit)).await
    }

    async fn log(&self, entry: WorkEntry) -> Result<Posted, NotPosted> {
        self.jira.post(&NewPost::Time(entry)).await
    }

    /// What Jira got at this path, except for questions.
    fn posted(&self, path: &str) -> Vec<Value> {
        let seen = self.fake.seen().into_iter();
        let posted = seen.filter(|x| x.method != "GET" && x.url.path() == path);
        posted
            .map(|x| serde_json::from_slice(&x.body).expect("JSON"))
            .collect()
    }

    fn time(&self) -> Timestamp {
        self.fake.edit(|data| data.clock.now())
    }
}

fn not_posted(why: &str) -> Result<Posted, NotPosted> {
    Err(NotPosted::Error(PortError::Refused(why.into())))
}

#[tokio::test(start_paused = true)]
async fn a_comment_goes_to_jira_as_a_document_with_our_mark() {
    let (reader, _) = Reader::once(talked()).await;

    assert_eq!(reader.add(new()).await, Ok(Posted::AsSaid));

    let body = json!({"type": "doc", "version": 1, "content": [{"type": "paragraph", "content": [
        {"type": "text", "text": "It "},
        {"type": "text", "text": "is", "marks": [{"type": "em"}]},
        {"type": "text", "text": "."},
    ]}]});
    let mark = json!({"key": "cruisectl.draft", "value": {"id": MARK}});
    assert_eq!(
        reader.posted(COMMENTS),
        [json!({"body": body, "properties": [mark]})]
    );
}

#[tokio::test(start_paused = true)]
async fn a_reply_keeps_the_limits_of_the_comment() {
    let (reader, _) = Reader::once(talked()).await;
    let kind = PostKind::Reply("501".into());
    let open = reader.jira.open_post(&key(1), &kind).await.expect("a form");
    assert_eq!(open.form.audience, Some(staff()));
    let answered = open.form.answered.expect("the other one");
    assert_eq!(answered.audience, Some(staff()));

    assert_eq!(reader.add(answer()).await, Ok(Posted::AsSaid));

    let sent = &reader.posted(COMMENTS)[0];
    let limits = json!({"type": "group", "identifier": "7f1a"});
    assert_eq!(sent["visibility"], limits);
}

#[tokio::test(start_paused = true)]
async fn a_reply_is_not_sent_if_others_would_see_it_than_was_said() {
    let (reader, _) = Reader::once(talked()).await;
    let public = NewComment {
        audience: None,
        ..answer()
    };

    let result = reader.add(public).await;

    assert_eq!(result, Err(NotPosted::Audience(Some(staff()))));
    assert_eq!(reader.posted(COMMENTS), [] as [Value; 0]);
}

#[tokio::test(start_paused = true)]
async fn an_answer_to_a_deleted_comment_keeps_the_limits_that_were_said() {
    let (reader, _) = Reader::once(talked()).await;
    reader.fake.edit(|data| data.comment(1, Vec::new()));

    assert_eq!(reader.add(answer()).await, Ok(Posted::AsSaid));

    assert_eq!(reader.posted(COMMENTS)[0]["visibility"]["type"], "group");
}

#[tokio::test(start_paused = true)]
async fn a_service_project_is_refused() {
    let mut data = talked();
    data.issue(1).fields["project"]["projectTypeKey"] = json!("service_desk");
    let (reader, _) = Reader::once(data).await;

    let details = reader.jira.details(&key(1), None).await.expect("a story");
    let why = details.closed.comments.expect("a reason");
    assert!(why.contains("customers would see"), "{why}");
    for kind in [PostKind::Comment, PostKind::Edit("502".into())] {
        let open = reader.jira.open_post(&key(1), &kind).await;
        assert_eq!(open, refused(&why));
    }
    assert_eq!(reader.add(new()).await, not_posted(&why));
    assert_eq!(reader.change(edit()).await, not_posted(&why));
    assert_eq!(reader.changes(), [] as [Value; 0]);
    // Customers don't see logged time.
    assert_eq!(reader.log(work()).await, Ok(Posted::AsSaid));
}

#[tokio::test(start_paused = true)]
async fn a_lost_comment_is_looked_up() {
    for hides_properties in [false, true] {
        for (loss, is_there) in [(Loss::AfterIt, true), (Loss::BeforeIt, false)] {
            let (reader, _) = Reader::once(talked()).await;
            reader.fake.edit(|data| {
                data.posts.hides_properties = hides_properties;
                data.writes.loss = Some(loss);
            });
            let since = reader.time();

            let result = reader.add(new()).await;

            let is_unknown = matches!(result, Err(NotPosted::Error(PortError::NoAnswer(_))));
            assert!(is_unknown, "{result:?}");
            let found = reader.jira.find_post(&lost(PostKind::Comment, since)).await;
            assert_eq!(found, Ok(is_there.then_some(Posted::AsSaid)));
            assert_eq!(reader.posted(COMMENTS).len(), 1);
        }
    }
}

#[tokio::test(start_paused = true)]
async fn a_lost_comment_is_found_behind_many_newer_ones() {
    let mut data = talked();
    data.page = 2;
    let (reader, _) = Reader::once(data).await;
    let since = reader.time();
    assert_eq!(reader.add(new()).await, Ok(Posted::AsSaid));
    let mut other = comment("950", "priya-1", "And?");
    other["created"] = json!(reader.time().to_string());
    reader.fake.edit(|data| {
        let all = data.comments.get_mut(&10_001).expect("comments");
        all.extend((0..5).map(|_| other.clone()));
    });

    let found = reader.jira.find_post(&lost(PostKind::Comment, since)).await;
    assert_eq!(found, THERE);
}

#[tokio::test(start_paused = true)]
async fn a_lost_edit_and_lost_time_are_looked_up_too() {
    for hides_properties in [false, true] {
        let (reader, _) = Reader::once(talked()).await;
        reader
            .fake
            .edit(|data| data.posts.hides_properties = hides_properties);
        let since = reader.time();
        for kind in [PostKind::Edit("502".into()), PostKind::Time] {
            let lost = lost(kind.clone(), since);
            assert_eq!(reader.jira.find_post(&lost).await, Ok(None));
            reader
                .fake
                .edit(|data| data.writes.loss = Some(Loss::AfterIt));
            let result = match kind {
                PostKind::Time => reader.log(work()).await,
                _ => reader.change(edit()).await,
            };
            assert!(result.is_err());
            assert_eq!(reader.jira.find_post(&lost).await, THERE);
        }
    }
}

#[tokio::test(start_paused = true)]
async fn an_own_comment_changes_without_its_limits() {
    let (reader, _) = Reader::once(talked()).await;
    let kind = PostKind::Edit("502".into());
    let open = reader.jira.open_post(&key(1), &kind).await.expect("a form");
    let opened = OpenedComment {
        text: "Soon.".into(),
        body: doc("Soon."),
    };
    assert_eq!(open.opened, Some(opened));

    assert_eq!(reader.change(edit()).await, Ok(Posted::AsSaid));

    let sent = &reader.posted(&format!("{COMMENTS}/502"))[0];
    assert_eq!(sent["body"], doc("Now."));
    assert_eq!(sent.get("visibility"), None);
}

#[tokio::test(start_paused = true)]
async fn a_comment_of_somebody_else_can_not_be_edited() {
    let (reader, _) = Reader::once(talked()).await;
    let why = "You can only edit your own comments.";
    let kind = PostKind::Edit("501".into());
    assert_eq!(reader.jira.open_post(&key(1), &kind).await, refused(why));
    let other = CommentEdit {
        comment: "501".into(),
        ..edit()
    };
    assert_eq!(reader.change(other).await, not_posted(why));
    assert_eq!(reader.changes(), [] as [Value; 0]);
}

#[tokio::test(start_paused = true)]
async fn a_comment_that_changed_meanwhile_is_not_written_over() {
    let (reader, _) = Reader::once(talked()).await;
    reader
        .fake
        .edit(|data| data.comment(1, vec![comment("502", "alex-1", "Tomorrow.")]));

    let now = OpenedComment {
        text: "Tomorrow.".into(),
        body: doc("Tomorrow."),
    };
    assert_eq!(reader.change(edit()).await, Err(NotPosted::Changed(now)));

    reader.fake.edit(|data| data.comment(1, Vec::new()));
    let why = "This comment was deleted in Jira.";
    assert_eq!(reader.change(edit()).await, not_posted(why));
    assert_eq!(reader.changes(), [] as [Value; 0]);
}

#[tokio::test(start_paused = true)]
async fn started_has_the_format_jira_wants() {
    let (reader, _) = Reader::once(talked()).await;

    assert_eq!(reader.log(work()).await, Ok(Posted::AsSaid));

    let sent = &reader.posted(WORK)[0];
    assert_eq!(sent["started"], "2026-12-22T14:05:00.000+0100");
    assert_eq!(sent["timeSpentSeconds"], 5400);
    assert_eq!(sent.get("comment"), None);
    let seen = asked(&reader, WORK);
    assert_eq!(seen, Some("adjustEstimate=auto".into()));
}

fn asked(reader: &Reader, path: &str) -> Option<String> {
    let mut seen = reader.fake.seen().into_iter();
    let request = seen.find(|x| x.method == "POST" && x.url.path() == path)?;
    request.url.query().map(String::from)
}

#[tokio::test(start_paused = true)]
async fn a_day_is_the_sites_working_day() {
    let (reader, _) = Reader::once(talked()).await;

    let open = reader.jira.open_post(&key(1), &PostKind::Time).await;

    let day = open.expect("a form").form.day;
    let expected = WorkDay {
        day: 450,
        week: 1800,
    };
    assert_eq!(day, Some(expected));
    assert_eq!(work_minutes("1w 1d", day), Ok(2250));
}

#[tokio::test(start_paused = true)]
async fn time_can_not_be_logged_where_tracking_is_off() {
    let mut data = talked();
    data.posts.configuration = json!({"timeTrackingEnabled": false});
    let (reader, _) = Reader::once(data).await;

    let details = reader.jira.details(&key(1), None).await.expect("a story");

    let why = details.closed.time.expect("a reason");
    assert_eq!(why, "Time tracking is turned off in this Jira.");
    let open = reader.jira.open_post(&key(1), &PostKind::Time).await;
    assert_eq!(open, refused(&why));
}

#[tokio::test(start_paused = true)]
async fn the_working_day_is_asked_for_only_once() {
    let (reader, _) = Reader::once(talked()).await;
    for _ in 0..3 {
        let details = reader.jira.details(&key(1), None).await.expect("a story");
        assert_eq!(details.closed.time, None);
    }
    let asked = reader.requests_since(0);
    let asked = asked.iter().filter(|x| x.ends_with("/configuration"));
    // The board has one too.
    assert_eq!(asked.filter(|x| x.contains("/api/3/")).count(), 1);
}

#[tokio::test(start_paused = true)]
async fn without_the_right_there_is_no_form() {
    let mut data = talked();
    data.denied = vec!["ADD_COMMENTS", "EDIT_OWN_COMMENTS", "WORK_ON_ISSUES"];
    let (reader, _) = Reader::once(data).await;
    for (kind, what) in [
        (PostKind::Comment, "write comments"),
        (PostKind::Reply("501".into()), "write comments"),
        (PostKind::Edit("502".into()), "edit your comments"),
        (PostKind::Time, "log time"),
    ] {
        let why = format!("You may not {what} in this project. Ask a Jira administrator.");
        assert_eq!(reader.jira.open_post(&key(1), &kind).await, refused(&why));
    }
    // It can get lost while somebody writes.
    let why = "You do not have the permission to comment on this issue.";
    assert_eq!(reader.add(new()).await, not_posted(why));
}

#[tokio::test(start_paused = true)]
async fn everybody_in_the_project_can_be_mentioned() {
    let (reader, _) = Reader::once(talked()).await;
    reader.fake.edit(|data| {
        let bot = json!({"accountId": "bot", "displayName": "Bot", "accountType": "app"});
        data.posts.people.push(bot);
    });

    let open = reader.jira.open_post(&key(1), &PostKind::Comment).await;

    let person = |id: &str, name: &str| Person {
        id: id.into(),
        name: name.into(),
    };
    let people = open.expect("a form").form.people;
    assert_eq!(
        people,
        [person("alex-1", "Alex"), person("priya-1", "Priya")]
    );
}

#[tokio::test(start_paused = true)]
async fn a_comment_can_be_written_without_the_list_of_people() {
    let mut data = talked();
    let path = "/rest/api/3/user/assignable/search";
    let answer = crate::jira::fake::Reply::error(403, "No.");
    data.broken.insert(path.into(), answer);
    let (reader, _) = Reader::once(data).await;

    let open = reader.jira.open_post(&key(1), &PostKind::Comment).await;

    let notes = open.expect("a form").form.notes;
    assert_eq!(notes, ["Nobody can be mentioned now: No."]);
}

#[tokio::test(start_paused = true)]
async fn a_comment_does_not_leave_after_a_long_sleep() {
    let (reader, _) = Reader::once(talked()).await;
    let slow = reader.fake.edit(|data| {
        let story = json!({"fields": {"project": {"key": "PAY", "projectTypeKey": "software"}}});
        let reply = crate::jira::fake::Reply::json(200, &story).after(Duration::from_secs(5));
        data.once("/rest/api/3/issue/PAY-1", reply);
        data.clock.clone()
    });
    let sleeper = async {
        tokio::time::sleep(Duration::from_secs(1)).await;
        slow.sleep(Duration::from_secs(3600));
    };

    let (result, ()) = tokio::join!(reader.add(new()), sleeper);

    let is_unsent = matches!(result, Err(NotPosted::Error(PortError::NotSent(_))));
    assert!(is_unsent, "{result:?}");
    assert_eq!(reader.changes(), [] as [Value; 0]);
}

#[tokio::test(start_paused = true)]
async fn an_odd_number_never_gets_into_an_address() {
    let (reader, _) = Reader::once(talked()).await;
    let start = reader.fake.seen().len();
    let odd = CommentEdit {
        comment: "1/../2".into(),
        ..edit()
    };
    assert!(reader.change(odd).await.is_err());
    assert_eq!(reader.requests_since(start), [] as [String; 0]);
}
