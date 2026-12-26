//! What the user wants at once, and what is known about it afterwards.

use std::fmt::{self, Write};

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use super::Deed;
use crate::domain::{LineRemark, PrId, RemarkId};

/// A deed, and perhaps one that follows it. One question names both.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Errand {
    pub deed: Deed,
    /// Only sent if `deed` was surely made.
    pub then: Option<Deed>,
    /// How the engine names the user's text until it's sent, see [`KeptText`].
    pub text: Option<TextRef>,
    /// Only for the start of a workflow.
    pub start: Option<StartNames>,
}

/// What the question before a start has to say, and the deed doesn't know. As the
/// user saw it when they decided.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartNames {
    pub workflow: String,
    /// Such as `ci.yml`. Another workflow can have the same name.
    pub file: String,
    /// The inputs for which GitHub gets no value.
    pub unset: Vec<String>,
}

/// Names a text that the engine keeps for a form. Whoever changes a text gives it a
/// new ID, because another window can have the old one.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextRef {
    pub id: Uuid,
    /// The older versions, for which this one stands now.
    pub instead: Vec<Uuid>,
    /// The notes without a line whose words are in the text now. They leave the draft of
    /// the review once the text is kept.
    #[serde(default)]
    pub notes: Vec<LineRemark>,
}

impl TextRef {
    /// Whether this is one of its versions.
    pub fn names(&self, id: Uuid) -> bool {
        self.id == id || self.instead.contains(&id)
    }
}

impl From<Uuid> for TextRef {
    fn from(id: Uuid) -> Self {
        Self {
            id,
            ..Self::default()
        }
    }
}

impl From<Deed> for Errand {
    fn from(deed: Deed) -> Self {
        Self {
            deed,
            then: None,
            text: None,
            start: None,
        }
    }
}

impl Errand {
    /// Only these belong together: sending to the team with its reviewers, and a
    /// merge with the end of its branch.
    pub fn is_sound(&self) -> bool {
        match (&self.deed, &self.then) {
            (_, None) => true,
            (
                Deed::SetDraft {
                    pr,
                    head,
                    draft: false,
                },
                Some(Deed::AskReviewers {
                    pr: its, head: at, ..
                }),
            )
            | (
                Deed::Merge { pr, head, .. },
                Some(Deed::DeleteBranch {
                    pr: its, head: at, ..
                }),
            ) => pr == its && head == at,
            _ => false,
        }
    }
}

/// Tells a deed from all others, without any text of the user. The same deed of
/// somebody else has another one.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct DeedId(pub String);

impl DeedId {
    /// `me` is the ID of the GitHub login.
    pub fn of(me: Option<&str>, deed: &Deed) -> Self {
        // Neither can fail: a deed has only texts and numbers, and a `String` takes
        // everything.
        let bytes = serde_json::to_vec(&(me, deed)).unwrap_or_default();
        let mut id = String::new();
        for byte in Sha256::digest(bytes) {
            let _ = write!(id, "{byte:02x}");
        }
        Self(id)
    }
}

/// Something that a deed has made, which can be opened.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MadeItem {
    Pr(PrId),
    Run { repo: String, id: u64 },
    Comment { pr: PrId, id: RemarkId },
}

/// A deed that is not settled, as the user may know it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Doubt {
    pub id: DeedId,
    /// The time, action and target of its line in the log.
    pub at: Timestamp,
    pub what: String,
    pub target: String,
    /// Since when this is what is known. It grows with every change, so it tells an
    /// older state from a newer one.
    pub since: Timestamp,
    /// GitHub has it but isn't done. Otherwise nobody knows whether it was made.
    pub is_taken: bool,
}

/// How a deed ended that nobody has to wait for any more.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ended {
    pub id: DeedId,
    /// Since when that is known.
    pub since: Timestamp,
    /// Otherwise it surely wasn't made.
    pub is_made: bool,
}

/// A deed with a text that was not sent, or nobody knows. The form where it was
/// written offers it again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeptText {
    /// Another text has another one, see [`TextRef`].
    pub id: Uuid,
    /// The GitHub login that it was for.
    pub me: Option<String>,
    pub deed: Deed,
    /// See [`TextRef::notes`].
    #[serde(default)]
    pub notes: Vec<LineRemark>,
    pub at: Timestamp,
}

/// A run that GitHub was asked to cancel.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cancelled {
    pub repo: String,
    pub run: u64,
    pub attempt: u32,
    pub at: Timestamp,
}

impl fmt::Display for DeedId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
