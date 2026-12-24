//! What an AI has to do with a draft.

use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use super::draft::Draft;
use super::stage::DraftStage;
use super::template::Template;
use crate::domain::{AiNote, JiraAccount, StoryKey};

/// Until it is known which one writes.
const SOME_PROGRAM: &str = "An AI";
/// How Jira calls the epic of a story.
pub const EPIC: &str = "parent";

/// What an AI gave for a note.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum AiAnswer {
    #[default]
    Nothing,
    /// Words that are no story. They stand below the note.
    Raw,
    Story,
}

/// If this changes, [`DraftStore`](super::DraftStore) needs a new version number.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AiPart {
    /// The name of the program, for people.
    pub program: String,
    /// What the user asked for, in their words.
    pub note: String,
    /// The epic that they want it in.
    pub epic: Option<StoryKey>,
    /// Whether the program was still writing at the last save.
    pub is_writing: bool,
    #[serde(default)]
    pub answer: AiAnswer,
    /// Why the story didn't go to Jira, until the user changes it.
    pub why: Option<String>,
}

/// Tells the same note again without keeping its words. Spaces and capital letters
/// don't count.
#[must_use]
pub(crate) fn note_hash(note: &str) -> String {
    let words: Vec<_> = note.split_whitespace().collect();
    let bytes = Sha256::digest(words.join(" ").to_lowercase());
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

impl Draft {
    /// A note that an AI shall write a story from. Only [`Draft::placed`] says
    /// what a story is in this project.
    pub fn of_note(note: &AiNote, title: &str, account: Option<&JiraAccount>) -> Self {
        let text = note.text.trim();
        let epic = note.epic.as_ref();
        let epic = epic.map(|epic| (EPIC.into(), json!({ "key": epic.0 })));
        Self {
            id: note.id,
            title: title.into(),
            text: text.into(),
            fields: epic.into_iter().collect(),
            account: account.cloned(),
            ai: Some(AiPart {
                program: SOME_PROGRAM.into(),
                note: text.into(),
                epic: note.epic.clone(),
                is_writing: true,
                answer: AiAnswer::Nothing,
                why: None,
            }),
            ..Self::new("", "", &Template::default())
        }
    }

    /// Whether nobody knows yet for which project it is.
    pub fn is_unplaced(&self) -> bool {
        self.project.is_empty()
    }

    /// The same draft while this program writes it, or `None` as long as nobody
    /// knows which one.
    #[must_use]
    pub fn written_by(&self, program: Option<&str>) -> Self {
        let ai = self.ai.clone().map(|ai| AiPart {
            program: program.unwrap_or(SOME_PROGRAM).into(),
            is_writing: true,
            why: None,
            ..ai
        });
        Self { ai, ..self.clone() }
    }

    /// What the user asked an AI for.
    pub fn note(&self) -> Option<&str> {
        self.ai.as_ref().map(|ai| ai.note.as_str())
    }

    /// Whether an AI was asked for both with the same note, for the same project
    /// of the same account.
    pub fn has_note_of(&self, other: &Self) -> bool {
        let is_same = |(one, two): (&str, &str)| note_hash(one) == note_hash(two);
        self.account == other.account
            && self.project == other.project
            && self.note().zip(other.note()).is_some_and(is_same)
    }

    /// The same, also as long as nobody knows the project of one of them.
    pub fn may_share_note_with(&self, other: &Self) -> bool {
        let is_open = self.is_unplaced() || other.is_unplaced();
        self.has_note_of(other)
            || is_open
                && self.has_note_of(&Self {
                    project: self.project.clone(),
                    ..other.clone()
                })
    }

    /// Whether this was left by an earlier try of the same request, so that nobody
    /// needs it once `new` is there. What an AI said is only replaced if it has
    /// answered for `new`, too.
    pub fn is_older_try_of(&self, new: &Self, has_answer: bool) -> bool {
        let answer = self.ai.as_ref().map(|ai| ai.answer);
        let epic = |draft: &Self| draft.ai.as_ref().and_then(|ai| ai.epic.clone());
        self.id != new.id
            && self.stage == DraftStage::Writing
            && self.is_only_a_note()
            && (has_answer || answer == Some(AiAnswer::Nothing))
            && self.has_note_of(new)
            && epic(self) == epic(new)
    }

    /// Why an AI left it as a draft.
    pub fn ai_reason(&self) -> Option<&str> {
        self.ai.as_ref()?.why.as_deref()
    }

    /// Whether an AI was asked for it and gave no story. As soon as the user changes
    /// it, there is no reason in it any more, so it's their own.
    pub fn is_only_a_note(&self) -> bool {
        let ai = self.ai.as_ref();
        let is_untouched = |ai: &AiPart| ai.why.is_some() && ai.answer != AiAnswer::Story;
        ai.is_some_and(|ai| is_untouched(ai) && self.text.starts_with(&ai.note))
    }

    /// The same draft with what an AI gave for its note.
    #[must_use]
    pub fn answered(&self, title: String, text: String, answer: AiAnswer) -> Self {
        Self {
            title,
            text,
            version: Uuid::new_v4(),
            ai: self.ai.clone().map(|ai| AiPart { answer, ..ai }),
            ..self.clone()
        }
    }

    /// The same draft after the AI has stopped, and why it isn't a story.
    #[must_use]
    pub fn left_by_ai(&self, why: Option<String>) -> Self {
        let ai = self.ai.clone().map(|ai| AiPart {
            is_writing: false,
            why,
            ..ai
        });
        Self { ai, ..self.clone() }
    }
}
