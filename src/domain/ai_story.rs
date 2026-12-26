//! Stories that an AI program writes for the user.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::StoryKey;

/// The most stories that one request may make.
pub const MOST_AI_STORIES: usize = 5;
/// In characters.
pub const LONGEST_NOTE: usize = 4_000;

/// Which program gets the texts, and where it sends them. The user agrees to
/// exactly this: with another address, it's another one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AiTarget {
    /// What the program is called in a terminal, such as `claude`.
    pub program: String,
    /// The service behind it, for a program that has no usual one.
    pub provider: Option<String>,
    /// Services that the user's own settings name, with their addresses.
    pub services: Vec<String>,
}

/// What a story should be about.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AiNote {
    /// The ID of its draft. The window chooses it, so that the same note never
    /// becomes two drafts, however often it is sent.
    pub id: Uuid,
    pub text: String,
    /// The epic that the user chose for it.
    pub epic: Option<StoryKey>,
}

/// What the UI wants from an AI program.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AiRequest {
    /// Saves a draft for each note, writes the stories and creates them, or leaves
    /// them as drafts, as the settings say. `is_other_way` does the other one of
    /// the two.
    Write {
        notes: Vec<AiNote>,
        is_other_way: bool,
        /// What the user has just said yes to. Only drafts that wait for this
        /// answer are written then.
        agreed: Option<AiTarget>,
    },
    /// Looks for stories that are missing, in this epic or in the whole backlog.
    Suggest {
        /// For [`AiRequest::Stop`].
        id: Uuid,
        epic: Option<StoryKey>,
        agreed: Option<AiTarget>,
    },
    /// Finds out whether an agent can start on this story. Only a text that nobody has
    /// checked yet goes to an AI.
    Check {
        /// For [`AiRequest::Stop`].
        id: Uuid,
        story: StoryKey,
        agreed: Option<AiTarget>,
    },
    /// Never suggests this title again.
    Reject { title: String },
    /// Takes back [`AiRequest::Reject`].
    Restore { title: String },
    /// Stops the AI that writes this draft, or that looks for stories or checks one
    /// under this ID. The note stays.
    Stop { id: Uuid },
    /// Deletes a story that was made from this draft, if nobody changed it.
    TakeBack { id: Uuid, confirmed: bool },
}

/// What an AI suggests, the most useful first.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AiIdeas {
    /// Where the stories belong if the user wants them.
    pub epic: Option<StoryKey>,
    pub ideas: Vec<AiIdea>,
    /// Whether a picked one goes to Jira as soon as it is written.
    pub creates: bool,
    /// What the user has to know about the comparison with other stories.
    pub remark: Option<String>,
}

/// A story that the backlog may lack. All texts are single lines by the AI.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AiIdea {
    pub title: String,
    pub benefit: String,
    /// What is missing today.
    pub gap: String,
    /// The closest story, by the word of the AI. It exists.
    pub nearest: Option<StoryKey>,
    /// A story with nearly the same title, which cruisectl has found.
    pub similar: Option<String>,
    /// What only the team can answer.
    pub questions: Vec<String>,
}

/// A story that an AI wrote and that Jira has now.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AiStory {
    /// That of its draft, for [`AiRequest::TakeBack`].
    pub id: Uuid,
    pub key: StoryKey,
}

/// What became of a request to write.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AiResult {
    pub made: Vec<AiStory>,
    /// For the user.
    pub text: String,
    /// Whether everything went as asked.
    pub is_ok: bool,
    /// The notes that are no drafts, so only the window has them.
    pub unsaved: Vec<Uuid>,
}
