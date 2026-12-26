//! Stories in the making, and what the UI and the engine say about them.

use std::collections::BTreeMap;
use std::hash::{DefaultHasher, Hash, Hasher};

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use super::{AiIdeas, AiRequest, AiResult, AiTarget, EditPart, StoryForm, StoryKey, quoted};

/// A story of the user that Jira doesn't have, or that the board doesn't show yet.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Unsaved {
    /// That of its draft.
    pub id: Uuid,
    pub project: String,
    pub kind: String,
    pub title: String,
    /// Where it goes, `None` for the backlog.
    pub sprint: Option<u64>,
    pub estimate: Option<f32>,
    pub stage: UnsavedStage,
    /// Whether the disk has it, so that it can't get lost with the engine.
    pub is_on_disk: bool,
    /// When the search for an unclear one ends at the latest, if it goes on now.
    pub sought_until: Option<Timestamp>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum UnsavedStage {
    /// Nobody sent it yet.
    Writing,
    /// The AI program of this name writes it now.
    AiWrites(String),
    /// An AI wrote it, or tried to, and this is why it isn't in Jira.
    AiStopped(String),
    /// On its way to Jira.
    Saving,
    /// Jira's answer got lost, and nobody knows yet if there is a story.
    Unclear,
    /// No search found it, although that would be possible by now. Only the user
    /// decides whether to send it again.
    NotFound,
    /// Why Jira didn't take it.
    Refused(String),
    /// Jira has it. The board follows soon.
    Created(StoryKey),
}

impl Unsaved {
    /// What to call it, as long as there is no key.
    pub fn name(&self) -> &str {
        let title = self.title.trim();
        if title.is_empty() {
            "(no title)"
        } else {
            title
        }
    }
}

/// What the user typed for a story.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct StoryInput {
    pub project: String,
    /// The name of the work type.
    pub kind: String,
    pub title: String,
    /// Markdown, perhaps with hints of the template.
    pub text: String,
    /// By ID, as [`FormField::value`](super::FormField::value) makes them.
    pub fields: BTreeMap<String, Value>,
    pub estimate: Option<f32>,
    pub sprint: Option<u64>,
}

/// What a change replaced of somebody else. The engine keeps it until a window says
/// with [`StoryRequest::Shown`] that it has shown it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Notice {
    pub id: Uuid,
    pub text: String,
}

impl Notice {
    pub fn new(text: String) -> Self {
        let id = Uuid::new_v4();
        Self { id, text }
    }
}

/// A text of the user's editor as a question has shown it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KnownText {
    pub file: Uuid,
    /// Another one once the user has saved the file again.
    pub version: u64,
}

impl KnownText {
    pub fn of(file: Uuid, text: &str) -> Self {
        let mut version = DefaultHasher::new();
        text.hash(&mut version);
        Self {
            file,
            version: version.finish(),
        }
    }
}

/// A new story as a question about throwing it away has shown it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KnownDraft {
    pub version: Uuid,
    pub doubt: Option<DraftDoubt>,
}

/// Why a new story can be in Jira all the same.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DraftDoubt {
    /// Nobody knows what became of it.
    Sent,
    /// It was sent, and Jira doesn't show it.
    Missing,
}

/// What a window knows about the text that it sends. Several can have the same
/// draft open, and none may write over what it hasn't seen.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Typing {
    /// The versions that this window saw or wrote, the newest last. The draft has
    /// to be at one of them. There are several, since an answer can be on its way
    /// or lost.
    pub seen: Vec<Uuid>,
    /// Names the version with this text from now on.
    pub now: Uuid,
    /// The files of the user's editor whose text is part of this one, as the window
    /// has read them. They go once it is on disk.
    pub edited: Vec<KnownText>,
    /// The story of Jira that is edited, `None` for a new one. What is typed must
    /// never become the other.
    pub edits: Option<StoryKey>,
}

/// A text that nobody saved: it was still in the user's editor when its window was
/// closed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FoundText {
    /// Goes with the text into [`Typing::edited`], if the user wants it.
    pub file: Uuid,
    /// The ID of its field, `None` for the description.
    pub field: Option<String>,
    pub text: String,
}

impl FoundText {
    /// How it starts, behind a bar, or that there is nothing in it.
    pub fn start(&self) -> String {
        start_of(&self.text)
    }
}

/// The first lines of a text behind a bar, to know it again.
pub fn start_of(text: &str) -> String {
    first_lines(text).map_or_else(|| "It is empty.".into(), |start| quoted(&start))
}

/// The same without a bar, for a place where nothing of ours is. `None` if there
/// is nothing in it.
pub(super) fn first_lines(text: &str) -> Option<String> {
    const LINES: usize = 3;
    const LENGTH: usize = 50;
    let cut = |line: &str| {
        let start: String = line.chars().take(LENGTH).collect();
        let is_all = start.len() == line.len();
        if is_all { start } else { start + "…" }
    };
    let mut lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
    let mut start: Vec<String> = lines.by_ref().take(LINES).map(cut).collect();
    if start.is_empty() {
        return None;
    }
    start.extend(lines.next().map(|_| "…".into()));
    Some(start.join("\n"))
}

/// A story that is open for writing.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StoryPage {
    pub id: Uuid,
    /// For [`Typing::seen`].
    pub version: Uuid,
    pub form: StoryForm,
    pub input: StoryInput,
    /// What the user should know, such as a mistake in a template.
    pub notes: Vec<String>,
    pub found: Option<FoundText>,
    /// `None` for a new story.
    pub edit: Option<EditPart>,
}

/// What the UI wants from the engine for a new story, or for a story that is
/// edited. Those have IDs too, so what is typed goes the same way.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum StoryRequest {
    /// A new draft with the template of this work type, or of the usual one.
    /// It isn't kept before the first [`StoryRequest::Keep`].
    Start { sprint: Option<u64> },
    /// The same draft with another work type.
    Kind {
        id: Uuid,
        typing: Typing,
        input: StoryInput,
        kind: String,
    },
    /// Goes on with a draft.
    Open { id: Uuid },
    /// Edits a story of Jira, or goes on with that.
    Edit { key: StoryKey },
    /// Saves what was typed on this computer.
    Keep {
        id: Uuid,
        typing: Typing,
        input: StoryInput,
    },
    /// Creates the story, or changes the one that is edited. `agreed` means that
    /// the user knows the problems of the text, and `confirmed` that the whole team
    /// may see it.
    Send {
        id: Uuid,
        typing: Typing,
        input: StoryInput,
        agreed: bool,
        confirmed: bool,
    },
    /// Looks for the story of a lost answer.
    LookAgain { id: Uuid },
    /// Sends a story again that wasn't found. `confirmed` as for
    /// [`StoryRequest::Send`].
    CreateAnyway { id: Uuid, confirmed: bool },
    /// Throws a draft or an edit away. A window with the form names what it knew of
    /// the text, as in [`Typing::seen`], and has asked the user. `known` and `texts`
    /// are what the user has read in the engine's own question: how a new story was
    /// then, and those texts of the editor that go with it. If that isn't all that
    /// would be lost now, the engine asks.
    Drop {
        id: Uuid,
        seen: Option<Vec<Uuid>>,
        known: Option<KnownDraft>,
        texts: Vec<KnownText>,
    },
    /// The window has shown the [`Notice`] with this ID.
    Shown { notice: Uuid },
    /// Something with an AI program.
    Ai(AiRequest),
    /// The user's own word that an agent can start on this story, or that they take that
    /// back.
    SayReady { key: StoryKey, is_ready: bool },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum StoryAnswer {
    Page(Box<StoryPage>),
    /// The draft is on disk. It can have got another ID. The remarks are about
    /// its text.
    Kept {
        id: Uuid,
        remarks: Vec<String>,
        /// Why the text is a draft of its own now, if it is.
        moved: Option<String>,
    },
    /// Nothing was sent: the user has to know these problems of the text first.
    NeedsAgreement(Vec<String>),
    /// Nothing was sent: the whole team would see it.
    NeedsConfirmation(String),
    /// Nothing was thrown away: this would be lost. A yes sends the request, which
    /// names all that the question has named.
    WouldLose {
        question: String,
        yes: Box<StoryRequest>,
    },
    /// Nothing was sent, and the text is still open for writing.
    NotSent {
        id: Uuid,
        why: String,
    },
    Done(String),
    /// The change is in Jira. But this text of somebody else came in at the same
    /// moment and isn't in the story any more.
    Replaced(Notice),
    /// Jira has some of the change. The form goes on with this page, whose notes
    /// say what is left and why. The text is as in [`StoryAnswer::Replaced`].
    Partly {
        page: Box<StoryPage>,
        replaced: Option<Notice>,
    },
    Failed(String),
    /// A story that an AI wrote can't be deleted again, and this is why.
    Stays(String),
    /// Nothing was sent to the AI: the user has to agree to this program and
    /// address first. A yes sends the same request with the target.
    /// The notes are drafts already, except for the `unsaved` ones.
    NeedsAiConsent {
        question: String,
        target: Box<AiTarget>,
        unsaved: Vec<Uuid>,
    },
    AiEnded(AiResult),
    /// What an AI suggests. Nothing was created.
    Ideas(AiIdeas),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_is_known_by_its_first_lines() {
        assert_eq!(start_of("\n One\n\nTwo\n"), "│ One\n│ Two");
        assert_eq!(start_of("1\n2\n3\n\n4\n5"), "│ 1\n│ 2\n│ 3\n│ …");
        assert_eq!(start_of(&"ü".repeat(51)), format!("│ {}…", "ü".repeat(50)));
        assert_eq!(start_of(" \n\t"), "It is empty.");
    }
}
