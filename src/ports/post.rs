//! Comments and logged time, as the engine hands them to Jira.

use jiff::{Timestamp, ZonedDateTime};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use super::PortError;
use crate::domain::{Audience, Person, PostForm, PostKind, StoryKey};

/// What there is to write with, and for an edit the comment as it is now.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OpenPost {
    pub form: PostForm,
    pub opened: Option<OpenedComment>,
    /// The comment to answer was deleted, so nobody knows any more who saw it.
    pub is_gone: bool,
}

/// A comment as the user began to edit it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OpenedComment {
    /// Markdown, with placeholders for what that can't express.
    pub text: String,
    /// As the service keeps it, to notice what others do to it.
    pub body: Value,
}

#[derive(Clone, Debug, PartialEq)]
pub enum NewPost {
    Comment(NewComment),
    /// Only of the user, and only if nobody else changed it since.
    Edit(CommentEdit),
    /// Lowers the remaining estimate too.
    Time(WorkEntry),
}

impl NewPost {
    pub fn key(&self) -> &StoryKey {
        match self {
            Self::Comment(new) => &new.key,
            Self::Edit(edit) => &edit.key,
            Self::Time(entry) => &entry.key,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewComment {
    pub key: StoryKey,
    /// Goes with the comment, so that it can be found after a lost answer.
    pub mark: Uuid,
    /// Markdown.
    pub text: String,
    /// Whose names in the text become mentions.
    pub people: Vec<Person>,
    /// The ID of the comment that this one answers.
    pub answers: Option<String>,
    /// Who sees it, as the user was told.
    pub audience: Option<Audience>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CommentEdit {
    pub key: StoryKey,
    pub comment: String,
    pub mark: Uuid,
    pub text: String,
    pub people: Vec<Person>,
    pub audience: Option<Audience>,
    /// What it should still be.
    pub opened: Value,
}

#[derive(Clone, Debug, PartialEq)]
pub struct WorkEntry {
    pub key: StoryKey,
    pub mark: Uuid,
    pub minutes: u32,
    pub started: ZonedDateTime,
    pub text: String,
    pub people: Vec<Person>,
}

/// One of ours whose answer got lost.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LostPost {
    pub key: StoryKey,
    pub kind: PostKind,
    pub mark: Uuid,
    /// When it was sent first.
    pub since: Timestamp,
    /// For logged time.
    pub started: Option<Timestamp>,
    /// Who was to see it.
    pub audience: Option<Audience>,
}

/// Something that the service has now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Posted {
    AsSaid,
    /// Others see it than the user was told.
    OtherReaders {
        now: Option<Audience>,
        /// Its ID, if it is known.
        comment: Option<String>,
    },
    /// Nobody knows who sees it.
    UnknownReaders {
        comment: Option<String>,
    },
}

/// Why something wasn't sent, or perhaps wasn't.
#[derive(Clone, Debug, PartialEq)]
pub enum NotPosted {
    /// Nothing was sent: others would see it than the user was told.
    Audience(Option<Audience>),
    /// Nothing was sent: somebody changed the comment, and this is how it is now.
    Changed(OpenedComment),
    /// As for every change.
    Error(PortError),
}

impl From<PortError> for NotPosted {
    fn from(error: PortError) -> Self {
        Self::Error(error)
    }
}
