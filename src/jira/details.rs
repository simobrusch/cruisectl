//! Reads one story as a whole, for somebody who opened it.

use serde_json::Value;

use super::client::Client;
use super::comment::{SERVICE, is_service};
use super::memory::Memory;
use super::stories::key;
use super::wire::{number, text};
use super::worklog::{TIME_IS_OFF, Tracking, tracking};
use super::{adf, thread, wire};
use crate::domain::{Attachment, Block, Closed, Linked, StoryDetails, StoryKey};
use crate::ports::PortError;

const FIELDS: &str = "summary,description,subtasks,issuelinks,attachment,project";

/// `site` is the host name for the address that people open. If the story still
/// has `known` comments, only the newest ones are read.
pub(super) async fn read(
    (client, memory): (&Client, &Memory),
    site: &str,
    asked: &StoryKey,
    known: Option<u64>,
) -> Result<StoryDetails, PortError> {
    let path = path(asked)?;
    let thread = format!("{path}/comment");
    let (story, asked) = (format!("https://{site}/browse/"), asked.clone());
    let query = [("fields", FIELDS)];
    let story = client.read_as(&path, &query, move |issue| story_of(&issue, &story, asked));
    let story = async { story.await.map_err(PortError::from) };
    let time = async { Ok(tracking(client, memory).await) };
    let thread = thread::read(client, &thread, known);
    let (story, thread, time) = tokio::try_join!(story, thread, time)?;
    // Whoever doesn't know it may try.
    let is_off = matches!(time, Ok(Tracking::Off));
    Ok(StoryDetails {
        closed: Closed {
            time: is_off.then(|| TIME_IS_OFF.into()),
            ..story.closed
        },
        comments: thread.comments,
        older_comments: thread.older,
        comment_total: thread.total,
        comments_problem: thread.problem,
        ..story
    })
}

/// Without its comments. `pages` is the start of the address of every story.
fn story_of(issue: &Value, pages: &str, asked: StoryKey) -> Result<StoryDetails, PortError> {
    if !issue["fields"].is_object() {
        return Err(wire::unexpected());
    }
    // Another one if the story moved to another project.
    let key = key(issue).unwrap_or(asked);
    let fields = &issue["fields"];
    let description = blocks(&fields["description"]);
    Ok(StoryDetails {
        title: text(&fields["summary"]).unwrap_or_default(),
        criteria: adf::criteria(&description),
        description,
        comments: Vec::new(),
        older_comments: 0,
        comment_total: 0,
        comments_problem: None,
        subtasks: each(&fields["subtasks"], |story| linked(story, String::new())),
        links: each(&fields["issuelinks"], link),
        attachments: each(&fields["attachment"], |file| Some(attachment(file))),
        url: format!("{pages}{key}"),
        closed: Closed {
            comments: is_service(&fields["project"]).then(|| SERVICE.into()),
            time: None,
        },
        key,
    })
}

/// The key becomes a part of the address, so it must not be anything else.
pub(super) fn path(key: &StoryKey) -> Result<String, PortError> {
    let is_plain = |c: char| c.is_ascii_alphanumeric() || "-_".contains(c);
    if key.0.is_empty() || !key.0.chars().all(is_plain) {
        let text = "Jira can't have a story with this key, so nothing was asked.";
        return Err(PortError::Refused(text.into()));
    }
    Ok(format!("/rest/api/3/issue/{key}"))
}

/// A text that nobody wrote is `null`.
pub(super) fn blocks(document: &Value) -> Vec<Block> {
    if document.is_null() {
        return Vec::new();
    }
    adf::read(document)
}

fn each<T>(values: &Value, read: impl Fn(&Value) -> Option<T>) -> Vec<T> {
    let values = values.as_array().into_iter().flatten();
    values.filter_map(read).collect()
}

/// Jira names the other story by its side of the link: if that is the outward
/// one, this story has the outward relation to it.
fn link(link: &Value) -> Option<Linked> {
    ["outward", "inward"].into_iter().find_map(|side| {
        let relation = text(&link["type"][side]).unwrap_or_default();
        linked(&link[format!("{side}Issue")], relation)
    })
}

fn linked(story: &Value, relation: String) -> Option<Linked> {
    let fields = &story["fields"];
    Some(Linked {
        relation,
        key: key(story)?,
        title: text(&fields["summary"]).unwrap_or_else(|| "(no title)".into()),
        status: text(&fields["status"]["name"]).unwrap_or_else(|| "Unknown".into()),
    })
}

fn attachment(file: &Value) -> Attachment {
    Attachment {
        name: text(&file["filename"]).unwrap_or_else(|| "(no name)".into()),
        size: number(&file["size"]).unwrap_or_default(),
    }
}
