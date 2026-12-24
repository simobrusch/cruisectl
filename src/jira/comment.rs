//! Writes comments, and changes those of the user.

use reqwest::Method;
use serde_json::{Value, json};
use uuid::Uuid;

use super::client::Client;
use super::create::MARK;
use super::details::path;
use super::post_text::{opened, post_text};
use super::wire::text;
use super::writer::Writer;
use crate::domain::{Audience, AudienceKind, StoryKey};
use crate::ports::{CHANGE_LIMIT, CommentEdit, NewComment, NewPost, NotPosted, PortError, Posted};

/// The mark of a change. A comment keeps its own one, so that it is still found
/// if its answer got lost too.
pub(super) const EDIT_MARK: &str = "cruisectl.edit";
const DESK: &str = "service_desk";
pub(super) const SERVICE: &str = "This is a story of a service project, where customers would see \
                                  the comment. Write it in your browser, where you can choose \
                                  who sees it.";
const UNKNOWN_PROJECT: &str = "Jira doesn't say what kind of project this is, so it's unclear \
                               whether customers would see the comment. Write it in your browser.";
const UNKNOWN_READERS: &str = "cruisectl can't read who sees this comment, so it can't be answered \
                               or changed here. Do it in your browser.";
const NOT_YOURS: &str = "You can only edit your own comments.";
pub(super) const GONE: &str = "This comment was deleted in Jira.";

/// What has to be so for a change that is ready to go.
type Ready = Result<Value, NotPosted>;

impl Writer<'_> {
    pub async fn post(&self, post: &NewPost) -> Result<Posted, NotPosted> {
        match post {
            NewPost::Comment(new) => self.comment(new).await,
            NewPost::Edit(edit) => self.edit_comment(edit).await,
            NewPost::Time(entry) => self.log_work(entry).await,
        }
    }

    /// Adds the comment. The limits of the one that it answers are read again:
    /// the user has to know who will see this.
    pub(super) async fn comment(&self, new: &NewComment) -> Result<Posted, NotPosted> {
        let path = format!("{}/comment", path(&new.key)?);
        let prepared = async {
            must_be_open(self.client, &new.key).await?;
            let answered = match &new.answers {
                Some(id) => one(self.client, &new.key, id).await?,
                None => None,
            };
            // Without the other one, the limits that the user saw stay.
            if let Some(answered) = answered {
                let now = audience(&answered)?;
                if now != new.audience {
                    return Ok(Err(NotPosted::Audience(now)));
                }
            }
            let text = post_text(&new.text, &new.people, None).map_err(PortError::Refused)?;
            let mut body = json!({"body": text.body, "properties": [mark(MARK, new.mark)]});
            if let Some(audience) = &new.audience {
                body["visibility"] = visibility(audience);
            }
            Ok(Ok(body))
        };
        let made = self.send_post(prepared, (Method::POST, &path, &[])).await?;
        Ok(posted(made.as_ref(), new.audience.as_ref(), None))
    }

    /// Changes the comment, if it is still as the user opened it.
    pub(super) async fn edit_comment(&self, edit: &CommentEdit) -> Result<Posted, NotPosted> {
        let path = format!("{}/comment/{}", path(&edit.key)?, digits(&edit.comment)?);
        let prepared = async {
            must_be_open(self.client, &edit.key).await?;
            let now = one(self.client, &edit.key, &edit.comment).await?;
            let now = now.ok_or_else(|| PortError::Refused(GONE.into()))?;
            must_be_own(&now, self.me)?;
            if now["body"] != edit.opened {
                let now = opened(&now["body"]).map_err(PortError::Refused)?;
                return Ok(Err(NotPosted::Changed(now)));
            }
            let readers = audience(&now)?;
            if readers != edit.audience {
                return Ok(Err(NotPosted::Audience(readers)));
            }
            let text = post_text(&edit.text, &edit.people, Some(&edit.opened));
            let text = text.map_err(PortError::Refused)?;
            // Jira may refuse a change of `visibility`, so it isn't sent. Whether
            // it stays then is only known from the answer.
            Ok(Ok(
                json!({"body": text.body, "properties": [mark(EDIT_MARK, edit.mark)]}),
            ))
        };
        let request = (Method::PUT, path.as_str(), [].as_slice());
        let changed = self.send_post(prepared, request).await?;
        let (told, id) = (edit.audience.as_ref(), Some(&edit.comment));
        Ok(posted(changed.as_ref(), told, id))
    }

    /// Sends it once, unless the preparation says that something is different now.
    /// Returns what Jira has made of it.
    pub(super) async fn send_post(
        &self,
        prepared: impl Future<Output = Result<Ready, PortError>>,
        request: (Method, &str, &[(&str, &str)]),
    ) -> Result<Option<Value>, NotPosted> {
        let start = self.now();
        let body = self.limit.prepare(prepared).await??;
        let turn = self.client.turn(self.limit).await?;
        // The computer may have slept. By now, someone may have looked for this in
        // vain and sent it again.
        if self.now().since(start) > CHANGE_LIMIT {
            let text = "This took too long, so nothing was sent. Try again.";
            return Err(PortError::NotSent(text.into()).into());
        }
        let sent = self.client.change(turn, request, &body, self.limit).await;
        Ok(sent.map_err(|failure| failure.error)?.body)
    }
}

/// Our mark as a property of a comment or of logged time.
pub(super) fn mark(key: &str, mark: Uuid) -> Value {
    json!({"key": key, "value": {"id": mark}})
}

/// Compares who sees the comment with what the user was told. `id` is its ID, if
/// that is known anyway.
pub(super) fn posted(
    comment: Option<&Value>,
    told: Option<&Audience>,
    id: Option<&String>,
) -> Posted {
    let named = comment.and_then(|comment| text(&comment["id"]));
    // Without an ID, this isn't a comment, and says nothing about who sees it.
    let now = comment.filter(|_| named.is_some()).map(audience);
    let comment = id.cloned().or(named);
    match now {
        Some(Ok(now)) => {
            let is_same = match (&now, told) {
                (Some(now), Some(told)) => now.is_same(told),
                (now, told) => now.is_none() && told.is_none(),
            };
            if is_same {
                Posted::AsSaid
            } else {
                Posted::OtherReaders { now, comment }
            }
        }
        Some(Err(_)) | None => Posted::UnknownReaders { comment },
    }
}

/// `None` if it was deleted, or if the user may not see it any more.
pub(super) async fn one(
    client: &Client,
    key: &StoryKey,
    id: &str,
) -> Result<Option<Value>, PortError> {
    let path = format!("{}/comment/{}", path(key)?, digits(id)?);
    match client.read::<Value>(&path, &[]).await {
        Ok(comment) => Ok(Some(comment)),
        Err(failure) if failure.status == Some(404) => Ok(None),
        Err(failure) => Err(failure.error),
    }
}

pub(super) fn must_be_own(comment: &Value, me: &str) -> Result<(), PortError> {
    if comment["author"]["accountId"] == me {
        return Ok(());
    }
    Err(PortError::Refused(NOT_YOURS.into()))
}

/// Returns the project of the story. In a service project, Jira would show every
/// comment from here to customers.
pub(super) async fn must_be_open(client: &Client, key: &StoryKey) -> Result<String, PortError> {
    let project = project(client, key).await?;
    if let Some(why) = closed(&project) {
        return Err(PortError::Refused(why.into()));
    }
    Ok(text(&project["key"]).unwrap_or_default())
}

pub(super) async fn project(client: &Client, key: &StoryKey) -> Result<Value, PortError> {
    let query = [("fields", "project")];
    let mut story: Value = client.get(&path(key)?, &query).await?;
    Ok(story["fields"]["project"].take())
}

/// Why nobody writes comments from here in this project.
pub(super) fn closed(project: &Value) -> Option<&'static str> {
    match project["projectTypeKey"].as_str() {
        Some(DESK) => Some(SERVICE),
        Some(_) => None,
        None => Some(UNKNOWN_PROJECT),
    }
}

/// Who sees it, `None` for everybody. An error if Jira names limits that can't be
/// read: those are never everybody.
pub(super) fn audience(comment: &Value) -> Result<Option<Audience>, PortError> {
    let given = &comment["visibility"];
    if given.is_null() {
        return Ok(None);
    }
    let kind = match given["type"].as_str() {
        Some("group") => Some(AudienceKind::Group),
        Some("role") => Some(AudienceKind::Role),
        _ => None,
    };
    let id = text(&given["identifier"]);
    let name = text(&given["value"]).or_else(|| id.clone());
    let found = kind.zip(name);
    let found = found.map(|(kind, name)| Audience { kind, id, name });
    found
        .map(Some)
        .ok_or_else(|| PortError::Refused(UNKNOWN_READERS.into()))
}

/// The same to show it.
pub(super) fn shown_audience(comment: &Value) -> Option<Audience> {
    audience(comment).unwrap_or_else(|_| {
        Some(Audience {
            kind: AudienceKind::Group,
            id: None,
            name: "that cruisectl can't read".into(),
        })
    })
}

/// By its ID if there is one: a group can get another name.
fn visibility(audience: &Audience) -> Value {
    let kind = match audience.kind {
        AudienceKind::Role => "role",
        AudienceKind::Group => "group",
    };
    match (&audience.id, audience.kind) {
        (Some(id), AudienceKind::Group) => json!({"type": kind, "identifier": id}),
        (Some(id), AudienceKind::Role) => {
            json!({"type": kind, "identifier": id, "value": audience.name})
        }
        (None, _) => json!({"type": kind, "value": audience.name}),
    }
}

/// The ID becomes a part of the address.
pub(super) fn digits(id: &str) -> Result<&str, PortError> {
    if !id.is_empty() && id.chars().all(|c| c.is_ascii_digit()) {
        return Ok(id);
    }
    let text = "Jira can't have a comment with this number, so nothing was asked.";
    Err(PortError::Refused(text.into()))
}
