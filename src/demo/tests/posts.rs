//! Comments and logged time in the demo.

use jiff::ZonedDateTime;
use uuid::Uuid;

use super::*;
use crate::domain::{Audience, PostKind, StoryDetails, plain};
use crate::ports::{
    CommentEdit, LostPost, NewComment, NewPost, NotPosted, OpenPost, PortError, Posted, WorkEntry,
};

const TALK: &str = "PAY-139";

async fn details(ports: &Ports, name: &str) -> StoryDetails {
    let details = ports.jira.details(&key(name), None).await;
    details.expect("a story")
}

async fn open(ports: &Ports, name: &str, kind: PostKind) -> Result<OpenPost, PortError> {
    ports.jira.open_post(&key(name), &kind).await
}

fn comment(name: &str, text: &str) -> NewComment {
    NewComment {
        key: key(name),
        mark: Uuid::new_v4(),
        text: text.into(),
        people: Vec::new(),
        answers: None,
        audience: None,
    }
}

fn lost(new: &NewComment) -> LostPost {
    LostPost {
        key: new.key.clone(),
        kind: PostKind::Comment,
        mark: new.mark,
        since: now(),
        started: None,
        audience: new.audience.clone(),
    }
}

#[tokio::test]
async fn a_comment_shows_in_its_story() {
    let ports = ports(now());
    let before = details(&ports, "PAY-142").await;
    let form = open(&ports, "PAY-142", PostKind::Comment).await;
    assert!(form.expect("a form").form.people.len() > 2);

    let new = NewPost::Comment(comment("PAY-142", "**Done** now"));
    assert_eq!(ports.jira.post(&new).await, Ok(Posted::AsSaid));

    let after = details(&ports, "PAY-142").await;
    assert_eq!(after.comment_total, before.comment_total + 1);
    let last = after.comments.last().expect("a comment");
    assert_eq!(
        (&*last.author.name, plain(&last.text)),
        ("Alex", "Done now".into())
    );
    let other = details(&ports, TALK).await;
    assert!(other.comments.iter().all(|comment| comment.id != last.id));
}

#[tokio::test]
async fn one_comment_is_only_for_a_role() {
    let ports = ports(now());
    let talk = details(&ports, TALK).await;
    let limited = talk.comments.iter().find(|x| x.audience.is_some());
    let limited = limited.expect("a limited comment");

    let form = open(&ports, TALK, PostKind::Reply(limited.id.clone())).await;

    let form = form.expect("a form").form;
    assert_eq!(form.audience, limited.audience);
    assert_eq!(form.answered.as_ref(), Some(limited));
    let role: Option<Audience> = form.audience;
    assert_eq!(
        role.expect("a role").to_string(),
        "only the role Developers"
    );
}

#[tokio::test]
async fn only_own_comments_change_and_one_changed_meanwhile() {
    let ports = ports(now());
    let talk = details(&ports, TALK).await;
    let by = |name: &str| {
        let mut all = talk.comments.iter();
        let found = all.find(|x| x.author.name == name);
        found.expect("a comment").id.clone()
    };
    let refused = open(&ports, TALK, PostKind::Edit(by("Lena"))).await;
    let why = "You can only edit your own comments.";
    assert_eq!(refused, Err(PortError::Refused(why.into())));

    let id = by("Alex");
    let opened = open(&ports, TALK, PostKind::Edit(id.clone())).await;
    let opened = opened.expect("a form").opened.expect("a text");
    let edit = |opened| {
        NewPost::Edit(CommentEdit {
            key: key(TALK),
            comment: id.clone(),
            mark: Uuid::new_v4(),
            text: "Yes, in all of them.".into(),
            people: Vec::new(),
            audience: None,
            opened,
        })
    };
    let first = ports.jira.post(&edit(opened.body)).await;
    let Err(NotPosted::Changed(now)) = first else {
        panic!("another text")
    };
    assert!(now.text.starts_with(&opened.text) && now.text != opened.text);
    assert_eq!(ports.jira.post(&edit(now.body)).await, Ok(Posted::AsSaid));

    let after = details(&ports, TALK).await;
    assert_eq!(after.comments.len(), talk.comments.len());
    let mut changed = after.comments.iter();
    let changed = changed.find(|x| x.id == id).expect("a comment");
    assert_eq!(plain(&changed.text), "Yes, in all of them.");
}

#[tokio::test]
async fn one_answer_gets_lost_and_the_comment_is_found() {
    let ports = ports(now());
    let new = comment("PAY-148", "Done");
    assert_eq!(ports.jira.find_post(&lost(&new)).await, Ok(None));

    let sent = ports.jira.post(&NewPost::Comment(new.clone())).await;

    assert!(matches!(
        sent,
        Err(NotPosted::Error(PortError::NoAnswer(_)))
    ));
    let found = ports.jira.find_post(&lost(&new)).await;
    assert_eq!(found, Ok(Some(Posted::AsSaid)));
    let again = NewPost::Comment(comment("PAY-148", "Once more"));
    assert_eq!(ports.jira.post(&again).await, Ok(Posted::AsSaid));
}

#[tokio::test]
async fn time_can_be_logged() {
    let ports = ports(now());
    let form = open(&ports, "PAY-142", PostKind::Time)
        .await
        .expect("a form");
    assert_eq!(form.form.day.map(|day| day.day), Some(480));
    let entry = |text: &str| {
        NewPost::Time(WorkEntry {
            key: key("PAY-142"),
            mark: Uuid::new_v4(),
            minutes: 90,
            started: ZonedDateTime::now(),
            text: text.into(),
            people: Vec::new(),
        })
    };
    assert_eq!(ports.jira.post(&entry("")).await, Ok(Posted::AsSaid));
    assert_eq!(ports.jira.post(&entry("Reviews")).await, Ok(Posted::AsSaid));
}

#[tokio::test]
async fn a_change_of_a_story_shows_in_its_time() {
    let ports = ports(now());
    let on_board = async |name: &str| {
        let stories = jira(&ports).await.stories;
        let story = stories.into_iter().find(|story| story.key == key(name));
        story.expect("a story").updated
    };
    assert_eq!(on_board("PAY-142").await, Some(now()));

    let new = NewPost::Comment(comment("PAY-142", "Done"));
    ports.jira.post(&new).await.expect("sent");

    let changed = on_board("PAY-142").await;
    assert!(changed > Some(now()));
    assert_eq!(details(&ports, "PAY-142").await.updated, changed);
    assert_eq!(on_board("PAY-142").await, changed, "only once");
    assert_eq!(on_board("PAY-155").await, Some(now()), "no other story");
}
