//! Comments and logged time that the user writes, and what the UI and the engine
//! say about them.

use std::fmt;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{FoundText, KnownText, Person, RichComment, StoryKey, Typing, unsaved::first_lines};

/// Who sees a comment, if not everybody who sees the story.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Audience {
    pub kind: AudienceKind,
    /// The name of a group can change, so this counts if there is one.
    pub id: Option<String>,
    pub name: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AudienceKind {
    Role,
    Group,
}

impl fmt::Display for Audience {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let kind = match self.kind {
            AudienceKind::Role => "role",
            AudienceKind::Group => "group",
        };
        write!(f, "only the {kind} {}", self.name)
    }
}

/// Such as `everybody who sees the story`.
pub fn readers(audience: Option<&Audience>) -> String {
    audience.map_or_else(
        || "everybody who sees the story".into(),
        ToString::to_string,
    )
}

/// What can't be done with a story here, and why.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Closed {
    pub comments: Option<String>,
    pub time: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PostKind {
    Comment,
    /// The ID of the comment that this one answers.
    Reply(String),
    /// The ID of the user's own comment that changes.
    Edit(String),
    /// Time spent, perhaps with a few words.
    Time,
}

impl PostKind {
    /// Such as `a comment`.
    pub fn name(&self) -> &'static str {
        match self {
            Self::Comment => "a comment",
            Self::Reply(_) => "an answer",
            Self::Edit(_) => "a changed comment",
            Self::Time => "logged time",
        }
    }
}

/// What the user typed.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PostInput {
    /// Markdown.
    pub text: String,
    /// The people that the user picked. Only their names become mentions, so
    /// that a text from elsewhere notifies nobody.
    pub people: Vec<Person>,
    /// As typed, such as `1h 30m`. Only for [`PostKind::Time`], like the next one.
    pub spent: String,
    /// The day and time in the user's time zone.
    pub started: String,
}

impl PostInput {
    pub fn is_empty(&self) -> bool {
        self.text.trim().is_empty() && self.spent.trim().is_empty()
    }

    /// Whether Jira would get the same.
    pub fn says_the_same(&self, other: &Self) -> bool {
        let words = |x: &Self| (x.text.trim().to_string(), x.spent.trim().to_string());
        words(self) == words(other) && self.started.trim() == other.started.trim()
    }

    pub fn start(&self) -> String {
        first_lines(&self.text).unwrap_or_else(|| self.spent.trim().into())
    }
}

/// How long a day and a week of work are at this Jira site, in minutes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkDay {
    pub day: u32,
    pub week: u32,
}

/// What is there to write with, as Jira says it now.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PostForm {
    /// Who will see it, `None` for everybody who sees the story.
    pub audience: Option<Audience>,
    /// Who can be mentioned.
    pub people: Vec<Person>,
    /// The comment that this one answers.
    pub answered: Option<RichComment>,
    /// `None` if nobody knows. Then only hours and minutes can be logged.
    pub day: Option<WorkDay>,
    /// What the user should know, such as a list that couldn't be read.
    pub notes: Vec<String>,
}

/// A comment or logged time that is open for writing.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PostPage {
    pub id: Uuid,
    pub key: StoryKey,
    pub kind: PostKind,
    /// For [`Typing::seen`].
    pub version: Uuid,
    pub form: PostForm,
    pub input: PostInput,
    /// Whether it is a draft from before.
    pub is_kept: bool,
    /// Whether Jira may have it already, because an answer got lost.
    pub may_be_there: bool,
    pub found: Option<FoundText>,
}

/// One that Jira doesn't have, as far as is known.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnsentPost {
    pub id: Uuid,
    pub key: StoryKey,
    pub kind: PostKind,
    /// The first words, to know it again.
    pub start: String,
    pub stage: PostStage,
    pub since: Timestamp,
    /// Whether the disk has it, so that it can't get lost with the engine.
    pub is_on_disk: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PostStage {
    Writing,
    Sending,
    /// Jira's answer got lost, and cruisectl looks for it.
    Unclear,
    /// It should be there by now, but Jira doesn't let cruisectl look for it.
    /// This says why.
    Unknown(String),
    /// Jira doesn't show it, although it should by now. Only the user decides
    /// whether to send it again.
    Missing,
    /// Why Jira didn't take it.
    Refused(String),
}

/// What the UI wants from the engine for comments and time.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PostRequest {
    /// Goes on with what is left of this kind for the story, or begins anew. It
    /// isn't kept before the first [`PostRequest::Keep`].
    Start { key: StoryKey, kind: PostKind },
    /// Goes on with this one. If its answer got lost, this looks for it first.
    Open { id: Uuid },
    /// Saves what was typed on this computer.
    Keep(TypedPost),
    /// Sends it, once the user said yes to the last question: `agreed` is its
    /// number.
    Send {
        post: TypedPost,
        agreed: Option<Uuid>,
    },
    /// Throws it away. The window names what it saw, as in [`Typing::seen`], and
    /// has asked the user. `confirmed` says whether they know that Jira may have
    /// it already.
    Drop {
        id: Uuid,
        seen: Vec<Uuid>,
        confirmed: bool,
        /// Those of the user's editor that the user knows to go with it.
        texts: Vec<KnownText>,
    },
}

/// What a window has, with all that is needed to keep it if nobody else knows it
/// any more.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TypedPost {
    pub id: Uuid,
    pub key: StoryKey,
    pub kind: PostKind,
    pub typing: Typing,
    pub input: PostInput,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PostAnswer {
    Page(Box<PostPage>),
    /// It is on disk. It can have got another ID, and this is why.
    Kept {
        id: Uuid,
        moved: Option<String>,
    },
    /// Nothing was sent: the user has to agree first.
    Ask {
        id: Uuid,
        question: String,
        agree: Uuid,
    },
    /// Nothing was sent, and it is still open for writing.
    NotSent {
        id: Uuid,
        why: String,
    },
    /// Nothing was thrown away: this would be lost. A yes sends the request, which
    /// names all that the question has named.
    WouldLose {
        question: String,
        yes: Box<PostRequest>,
    },
    Done(String),
    /// Jira has it, but not as the user was told. They have to look at it.
    Careful(String),
    Failed(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn who_sees_a_comment_is_said_in_words() {
        let of = |kind, name: &str| Audience {
            kind,
            id: None,
            name: name.into(),
        };
        let role = of(AudienceKind::Role, "Developers");
        let group = of(AudienceKind::Group, "staff");
        assert_eq!(readers(Some(&role)), "only the role Developers");
        assert_eq!(readers(Some(&group)), "only the group staff");
        assert_eq!(readers(None), "everybody who sees the story");
    }

    #[test]
    fn a_post_is_known_by_its_words_or_its_time() {
        let input = |text: &str, spent: &str| PostInput {
            text: text.into(),
            spent: spent.into(),
            ..PostInput::default()
        };
        assert_eq!(input("Done.\nReally", "1h").start(), "Done.\nReally");
        assert_eq!(input(" ", "1h ").start(), "1h");
        assert!(input(" \n", " ").is_empty());
        assert!(!input("", "1h").is_empty());
        assert!(input("Done.\n", "").says_the_same(&input("Done.", "")));
        assert!(!input("Done", "").says_the_same(&input("Done.", "")));
    }
}
