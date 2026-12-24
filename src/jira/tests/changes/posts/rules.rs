//! What must never happen with a comment, and what cruisectl doesn't know.

use super::*;
use crate::domain::{Audience, StoryDetails};
use crate::jira::Memory;
use crate::jira::fake::Reply;

const CONFIGURATION: &str = "/rest/api/3/configuration";

fn limited_edit() -> CommentEdit {
    CommentEdit {
        audience: Some(staff()),
        ..edit()
    }
}

/// The comment of the user, which only the staff sees.
fn limited() -> Data {
    let mut data = Data::scrum();
    let mut mine = comment("502", "alex-1", "Soon.");
    mine["visibility"] = json!({"type": "group", "identifier": "7f1a", "value": "staff"});
    data.comment(1, vec![mine]);
    data
}

const UNKNOWN: Posted = Posted::UnknownReaders { comment: None };

fn others(now: Option<Audience>) -> Posted {
    Posted::OtherReaders { now, comment: None }
}

impl Posted {
    /// The same about the comment with this ID.
    fn of(self, id: Option<&str>) -> Self {
        let comment = id.map(String::from);
        match self {
            Self::AsSaid => self,
            Self::OtherReaders { now, .. } => Self::OtherReaders { now, comment },
            Self::UnknownReaders { .. } => Self::UnknownReaders { comment },
        }
    }
}

fn refusal(result: &Result<Posted, NotPosted>) -> &str {
    match result {
        Err(NotPosted::Error(PortError::Refused(why))) => why,
        other => panic!("refused, not {other:?}"),
    }
}

impl Reader {
    async fn story(&self) -> StoryDetails {
        let story = self.jira.details(&key(1), None).await;
        story.expect("a story")
    }

    /// How often this was asked for.
    fn times(&self, path: &str) -> usize {
        let seen = self.fake.seen();
        seen.iter().filter(|x| x.url.path() == path).count()
    }
}

#[tokio::test(start_paused = true)]
async fn an_edit_says_if_others_see_the_comment_now() {
    let odd = json!({"type": "planet", "value": "Mars"});
    for (after, expected) in [
        (None, Posted::AsSaid),
        (Some(Value::Null), others(None)),
        (Some(odd), UNKNOWN),
    ] {
        let expected = expected.of(Some("502"));
        let (reader, _) = Reader::once(limited()).await;
        reader.fake.edit(|data| data.posts.limits_instead = after);

        assert_eq!(reader.change(limited_edit()).await, Ok(expected));
    }
}

#[tokio::test(start_paused = true)]
async fn a_new_comment_says_if_others_see_it() {
    for (after, expected) in [
        (None, Posted::AsSaid),
        (Some(Value::Null), others(None)),
        (Some(json!({"type": "role"})), UNKNOWN),
    ] {
        for of in [new(), answer()] {
            let (reader, _) = Reader::once(talked()).await;
            reader
                .fake
                .edit(|data| data.posts.limits_instead.clone_from(&after));
            let limited = NewComment {
                answers: None,
                audience: Some(staff()),
                ..of
            };

            let expected = expected.clone().of(Some("901"));
            assert_eq!(reader.add(limited).await, Ok(expected));
        }
    }
}

/// It says nothing about limits, which isn't the same as that there are none.
#[test]
fn an_answer_without_a_comment_is_not_everybody() {
    for told in [None, Some(staff())] {
        for body in [
            None,
            Some(json!({})),
            Some(json!({"id": null, "visibility": null})),
        ] {
            let posted = crate::jira::comment::posted(body.as_ref(), told.as_ref(), None);
            assert_eq!(posted, UNKNOWN, "{body:?}");
        }
    }
}

/// A new name of a group is no news, and Jira may add an ID.
#[tokio::test(start_paused = true)]
async fn the_same_group_by_another_name_is_no_news() {
    let (reader, _) = Reader::once(talked()).await;
    for limits in [
        json!({"type": "group", "identifier": "7f1a", "value": "crew"}),
        json!({"type": "group", "value": "staff"}),
    ] {
        reader
            .fake
            .edit(|data| data.posts.limits_instead = Some(limits));
        let limited = NewComment {
            audience: Some(staff()),
            ..new()
        };
        assert_eq!(reader.add(limited).await, Ok(Posted::AsSaid));
    }
}

/// The answer got lost, so the look has to say it.
#[tokio::test(start_paused = true)]
async fn a_look_says_who_sees_what_it_finds() {
    let odd = json!({"type": "planet", "value": "Mars"});
    for (after, expected) in [
        (None, Posted::AsSaid),
        (Some(Value::Null), others(None)),
        (Some(odd), UNKNOWN),
    ] {
        for (kind, id) in [
            (PostKind::Comment, "901"),
            (PostKind::Edit("502".into()), "502"),
        ] {
            let (reader, _) = Reader::once(limited()).await;
            let since = reader.time();
            reader.fake.edit(|data| {
                data.posts.limits_instead.clone_from(&after);
                data.writes.loss = Some(Loss::AfterIt);
            });
            let limited_new = NewComment {
                audience: Some(staff()),
                ..new()
            };
            let result = match kind {
                PostKind::Comment => reader.add(limited_new).await,
                _ => reader.change(limited_edit()).await,
            };
            assert!(result.is_err());
            let lost = LostPost {
                audience: Some(staff()),
                ..lost(kind, since)
            };

            let found = reader.jira.find_post(&lost).await;

            assert_eq!(found, Ok(Some(expected.clone().of(Some(id)))));
        }
    }
}

/// The change is there for sure, but the comment can't be read any more.
#[tokio::test(start_paused = true)]
async fn a_found_change_that_cannot_be_read_has_unknown_readers() {
    let (reader, _) = Reader::once(limited()).await;
    let since = reader.time();
    assert_eq!(reader.change(limited_edit()).await, Ok(Posted::AsSaid));
    let path = "/rest/api/3/issue/PAY-1/comment/502";
    reader.fake.edit(|data| {
        data.broken.insert(path.into(), Reply::error(500, "No."));
    });

    let lost = lost(PostKind::Edit("502".into()), since);
    let found = reader.jira.find_post(&lost).await;

    assert_eq!(found, Ok(Some(UNKNOWN.of(Some("502")))));
}

/// Its answer got lost, and the user changed it before a look had found it.
#[tokio::test(start_paused = true)]
async fn a_lost_comment_that_was_changed_is_still_found() {
    let (reader, _) = Reader::once(talked()).await;
    let since = reader.time();
    reader
        .fake
        .edit(|data| data.writes.loss = Some(Loss::AfterIt));
    assert!(reader.add(new()).await.is_err());
    let last = reader
        .fake
        .edit(|data| data.comments[&10_001].last().cloned())
        .expect("a comment");
    let changed = CommentEdit {
        comment: last["id"].as_str().expect("an ID").into(),
        opened: last["body"].clone(),
        mark: uuid::Uuid::new_v4(),
        ..edit()
    };
    assert_eq!(reader.change(changed).await, Ok(Posted::AsSaid));

    let found = reader.jira.find_post(&lost(PostKind::Comment, since)).await;

    assert_eq!(found, THERE);
}

#[tokio::test(start_paused = true)]
async fn an_edit_is_not_sent_if_others_see_the_comment_than_was_said() {
    let (reader, _) = Reader::once(limited()).await;

    let result = reader.change(edit()).await;

    assert_eq!(result, Err(NotPosted::Audience(Some(staff()))));
    assert_eq!(reader.changes(), [] as [Value; 0]);
}

/// Each of them would need a request of its own.
#[tokio::test(start_paused = true)]
async fn comments_from_before_the_lost_one_are_not_looked_at() {
    let mut data = talked();
    data.posts.hides_properties = true;
    let old = |number: u64| {
        let mut old = comment(&(1000 + number).to_string(), "alex-1", "Old.");
        old["created"] = json!("2020-01-01T10:00:00.000+0000");
        old
    };
    data.comment(1, (0..90).map(old).collect());
    let (reader, _) = Reader::once(data).await;
    let start = reader.fake.seen().len();

    let lost = lost(PostKind::Comment, reader.time());
    assert_eq!(reader.jira.find_post(&lost).await, Ok(None));

    assert_eq!(reader.requests_since(start).len(), 1);
}

#[tokio::test(start_paused = true)]
async fn the_clock_of_jira_may_be_a_little_behind() {
    let (reader, _) = Reader::once(talked()).await;
    assert_eq!(reader.add(new()).await, Ok(Posted::AsSaid));
    let later = reader.time() + jiff::SignedDuration::from_mins(5);

    let found = reader.jira.find_post(&lost(PostKind::Comment, later)).await;

    assert_eq!(found, THERE);
}

#[tokio::test(start_paused = true)]
async fn the_same_mark_from_somebody_else_does_not_count() {
    let (reader, _) = Reader::once(talked()).await;
    let since = reader.time();
    assert_eq!(reader.add(new()).await, Ok(Posted::AsSaid));
    assert_eq!(reader.log(work()).await, Ok(Posted::AsSaid));
    reader.fake.edit(|data| {
        let comments = data.comments.values_mut();
        let entries = comments.chain(data.posts.work.values_mut()).flatten();
        for entry in entries.filter(|entry| entry["properties"].is_array()) {
            entry["author"]["accountId"] = json!("priya-1");
        }
    });

    for kind in [PostKind::Comment, PostKind::Time] {
        let found = reader.jira.find_post(&lost(kind, since)).await;
        assert_eq!(found, Ok(None));
    }
}

#[tokio::test(start_paused = true)]
async fn whoever_left_the_project_is_not_offered() {
    let mut data = talked();
    let gone = json!({"accountId": "sam-1", "displayName": "Sam", "active": false});
    data.posts.people.push(gone);
    let (reader, _) = Reader::once(data).await;

    let open = reader.jira.open_post(&key(1), &PostKind::Comment).await;

    let people = open.expect("a form").form.people;
    assert!(people.iter().all(|person| person.name != "Sam"));
    assert_eq!(people.len(), 2);
}

#[tokio::test(start_paused = true)]
async fn limits_that_cannot_be_read_are_not_everybody() {
    let odd = [
        json!({"type": "role"}),
        json!({"type": "planet", "value": "Mars"}),
        json!("staff"),
    ];
    for limits in odd {
        let mut data = talked();
        let odd = |id: &str, author: &str| {
            let mut odd = comment(id, author, "Soon.");
            odd["visibility"] = limits.clone();
            odd
        };
        data.comment(1, vec![odd("501", "priya-1"), odd("502", "alex-1")]);
        let (reader, _) = Reader::once(data).await;
        let part = "can't read who sees this comment";

        for kind in [PostKind::Reply("501".into()), PostKind::Edit("502".into())] {
            let open = reader.jira.open_post(&key(1), &kind).await;
            let why = open.expect_err("no form").to_string();
            assert!(why.contains(part), "{why}");
        }
        let public = NewComment {
            audience: None,
            ..answer()
        };
        for result in [reader.add(public).await, reader.change(edit()).await] {
            assert!(refusal(&result).contains(part), "{result:?}");
        }
        assert_eq!(reader.changes(), [] as [Value; 0]);
        let shown = reader.story().await.comments[0].audience.clone();
        assert!(shown.expect("limits").to_string().contains("can't read"));
    }
}

#[tokio::test(start_paused = true)]
async fn an_unknown_kind_of_project_is_refused() {
    let mut data = talked();
    let project = &mut data.issue(1).fields["project"];
    project
        .as_object_mut()
        .expect("a project")
        .remove("projectTypeKey");
    let (reader, _) = Reader::once(data).await;

    let why = reader.story().await.closed.comments.expect("a reason");
    assert!(why.contains("whether customers would see"), "{why}");
    let open = reader.jira.open_post(&key(1), &PostKind::Comment).await;
    assert_eq!(open, refused(&why));
    assert_eq!(refusal(&reader.add(new()).await), why);
}

/// The draft knows who was to see the answer, the comment doesn't any more.
#[tokio::test(start_paused = true)]
async fn a_deleted_comment_is_named_when_it_is_answered() {
    let (reader, _) = Reader::once(talked()).await;
    reader.fake.edit(|data| data.comment(1, Vec::new()));

    let kind = PostKind::Reply("501".into());
    let open = reader.jira.open_post(&key(1), &kind).await.expect("a form");

    assert!(open.is_gone);
    let edit = PostKind::Edit("502".into());
    let open = reader.jira.open_post(&key(1), &edit).await;
    assert_eq!(open, refused("This comment was deleted in Jira."));
}

#[tokio::test(start_paused = true)]
async fn a_story_does_not_wait_long_for_the_settings_of_jira() {
    let mut data = talked();
    let slow = Reply::json(200, &json!({"timeTrackingEnabled": false}));
    data.broken
        .insert(CONFIGURATION.into(), slow.after(Duration::from_secs(10)));
    let (reader, _) = Reader::once(data).await;
    let start = tokio::time::Instant::now();

    let story = reader.story().await;

    assert!(start.elapsed() < Duration::from_secs(2));
    assert_eq!((story.closed.time, story.comments.len()), (None, 2));
}

#[tokio::test(start_paused = true)]
async fn after_an_error_not_every_story_asks_for_the_settings() {
    let mut data = talked();
    data.broken
        .insert(CONFIGURATION.into(), Reply::error(500, "No."));
    let (reader, _) = Reader::once(data).await;
    reader.story().await;
    let first = reader.times(CONFIGURATION);

    for _ in 0..3 {
        assert_eq!(reader.story().await.closed.time, None);
    }

    assert_eq!(reader.times(CONFIGURATION), first);
}

#[tokio::test(start_paused = true)]
async fn time_tracking_that_was_turned_on_is_noticed() {
    let mut data = talked();
    let on = data.posts.configuration.clone();
    data.posts.configuration = json!({"timeTrackingEnabled": false});
    let (reader, _) = Reader::once(data).await;
    assert!(reader.story().await.closed.time.is_some());

    reader.fake.edit(|data| data.posts.configuration = on);

    let open = reader.jira.open_post(&key(1), &PostKind::Time).await;
    assert!(open.is_ok(), "the form asks again: {open:?}");
    assert_eq!(reader.story().await.closed.time, None);
}

#[tokio::test(start_paused = true)]
async fn tracking_without_details_is_not_off() {
    let mut data = talked();
    data.posts.configuration = json!({"timeTrackingEnabled": true});
    let (reader, _) = Reader::once(data).await;

    assert_eq!(reader.story().await.closed.time, None);
    let open = reader.jira.open_post(&key(1), &PostKind::Time).await;
    assert_eq!(open.expect("a form").form.day, None);
}

#[tokio::test]
async fn another_person_learns_nothing_from_the_last_one() {
    use crate::jira::worklog::Tracking;
    let memory = Memory::default();
    memory.keep_for(Some("alex-1"));
    memory.keep_tracking(Tracking::Off);
    memory.keep_for(Some("alex-1"));
    assert_eq!(memory.tracking(), Some(Tracking::Off));

    memory.keep_for(Some("priya-1"));

    assert_eq!(memory.tracking(), None);
}
