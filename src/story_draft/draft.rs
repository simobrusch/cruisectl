//! A story that isn't in Jira yet.

use std::collections::BTreeMap;
use std::hash::{DefaultHasher, Hash, Hasher};

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

use super::hints::{TextProblem, plain};
use super::plan::CopyReason;
use super::sections::{Section, empty};
use super::stage::{DraftStage, SEARCH_DELAY, Try};
use super::template::Template;

/// Holds what the user typed, letter by letter: clean it before showing.
///
/// If this type or a type in it changes, [`DraftStore`](super::DraftStore)
/// needs a new version number.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Draft {
    pub id: Uuid,
    /// The key of the Jira project, such as `PAY`.
    pub project: String,
    /// The name of the work type in Jira.
    pub kind: String,
    pub title: String,
    /// Markdown with hints. Send [`Draft::text_to_send`] instead.
    pub text: String,
    /// Other fields by their ID in Jira, with values as Jira takes them.
    pub fields: BTreeMap<String, Value>,
    /// Goes to Jira with the story, to find it again if the answer gets lost.
    /// Search for [`Draft::marks`], which has the earlier ones too.
    pub mark: Uuid,
    pub stage: DraftStage,
    /// Those of the template, to tell what the user added.
    pub sections: Vec<Section>,
    /// Each time it was sent, the last one at the end.
    pub(super) tries: Vec<Try>,
    /// The hash of the text whose problems the user accepted.
    #[serde(skip)]
    pub(super) confirmed: Option<u64>,
    /// `None` before the first save.
    #[serde(skip)]
    pub(super) last: Option<LastSave>,
}

/// What this window saved or loaded last.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct LastSave {
    /// Changes with every save.
    pub revision: Uuid,
    pub stage: DraftStage,
    pub content: u64,
}

/// What a save changed. The user may have typed on meanwhile, so this is applied
/// to the current draft with [`Draft::after`].
#[derive(Clone, Debug, PartialEq, Eq)]
#[must_use = "without `Draft::after`, the next save makes a second draft"]
pub struct Saved {
    pub(super) id: Uuid,
    pub(super) mark: Uuid,
    pub(super) revision: Uuid,
    /// As written, which isn't always what the caller asked for.
    pub(super) stage: DraftStage,
    pub(super) tries: Vec<Try>,
    /// [`Draft::content`] of what was saved.
    pub(super) content: u64,
    pub(super) first_sent: bool,
    /// Why this became a draft of its own beside the one on disk, if it did.
    pub copied: Option<CopyReason>,
}

impl Saved {
    /// Whether this save changed the draft to [`DraftStage::Sent`]. Only then may
    /// the story be created now, with the mark that [`Draft::after`] gives.
    pub fn may_be_sent(&self) -> bool {
        self.first_sent
    }
}

impl Draft {
    /// A draft with the text of the template. Nothing is on disk before the
    /// first save.
    pub fn new(project: &str, kind: &str, template: &Template) -> Self {
        let labels = (!template.labels.is_empty()).then(|| json!(template.labels));
        // Jira keeps the epic of a story as its parent.
        let epic = template.epic.as_ref().map(|key| json!({"key": key}));
        let fields = [("labels", labels), ("parent", epic)];
        let filled = |(id, value): (&str, Option<Value>)| Some((id.to_string(), value?));
        Self {
            id: Uuid::new_v4(),
            project: project.into(),
            kind: kind.into(),
            title: template.title_prefix.clone(),
            text: template.text.clone(),
            fields: fields.into_iter().filter_map(filled).collect(),
            mark: Uuid::new_v4(),
            stage: DraftStage::Writing,
            sections: template.sections.clone(),
            tries: Vec::new(),
            confirmed: None,
            last: None,
        }
    }

    /// The description without hints, still as Markdown. Fails with the first
    /// problem that keeps the draft from being sent.
    pub fn text_to_send(&self) -> Result<String, TextProblem> {
        let plain = plain(&self.text);
        match plain
            .problems
            .into_iter()
            .find(|one| self.is_stopped_by(one))
        {
            Some(problem) => Err(problem),
            None => Ok(plain.text),
        }
    }

    /// What the user should know about the text before it is sent, such as a hint
    /// that hides all that follows. A serious one keeps the draft from being sent
    /// until the text is changed or, unless [`TextProblem::must_change`] is set,
    /// the user agrees and the caller goes on with [`Draft::confirmed`].
    pub fn problems(&self) -> Vec<TextProblem> {
        plain(&self.text).problems
    }

    /// This draft after the user saw its [`Draft::problems`] and wants to send it
    /// all the same. Counts for this text only, and isn't kept on disk.
    #[must_use]
    pub fn confirmed(&self) -> Self {
        Self {
            confirmed: Some(hash(&self.text)),
            ..self.clone()
        }
    }

    fn is_stopped_by(&self, problem: &TextProblem) -> bool {
        let is_confirmed = || self.confirmed == Some(hash(&self.text));
        problem.serious && (problem.must_change || !is_confirmed())
    }

    /// The titles of the template's sections that hold nothing, only hints or
    /// only what the template said there. Clean them before showing.
    pub fn empty_sections(&self) -> Vec<&str> {
        empty(&self.sections, &self.text)
    }

    /// Whether the user may send this story. If [`Draft::marks`] has any, Jira
    /// must be searched for them first. Then save the draft as
    /// [`DraftStage::Sent`] and look at [`Saved::may_be_sent`].
    pub fn can_be_sent(&self) -> bool {
        self.stage != DraftStage::Sent
            && self.last_stage() != Some(&DraftStage::Sent)
            && self.text_to_send().is_ok()
    }

    /// The marks under which this may be a story in Jira already. Search for all
    /// of them before each new try. Empty if it was never sent.
    pub fn marks(&self) -> Vec<Uuid> {
        self.tries.iter().map(|one| one.mark).collect()
    }

    /// When it was sent last.
    pub fn sent_at(&self) -> Option<Timestamp> {
        self.tries.iter().map(|one| one.at).max()
    }

    /// Whether a search that starts `now` and finds none of the [`Draft::marks`]
    /// proves that there is no story: only [`SEARCH_DELAY`] after the last
    /// try. Until then, or if the clock was set back, leave the draft at
    /// [`DraftStage::Sent`].
    pub fn may_be_missing(&self, now: Timestamp) -> bool {
        let sent_at = self.sent_at();
        sent_at.is_some_and(|sent_at| now.duration_since(sent_at) >= SEARCH_DELAY)
    }

    /// Whether the user would see no difference.
    pub(super) fn has_content_of(&self, other: &Self) -> bool {
        self.project == other.project
            && self.kind == other.kind
            && self.title == other.title
            && self.text == other.text
            && self.fields == other.fields
    }

    /// Whether the other one has this content and all marks of this one. A mark
    /// that only this one has may lead to a story.
    pub(super) fn adds_nothing_to(&self, other: &Self) -> bool {
        let marks = other.marks();
        self.has_content_of(other) && self.marks().iter().all(|mark| marks.contains(mark))
    }

    /// A hash of what the user sees. Another version of Rust may compute another
    /// one; then a text counts as changed, which loses nothing.
    pub(super) fn content(&self) -> u64 {
        hash(&(
            &self.project,
            &self.kind,
            &self.title,
            &self.text,
            &self.fields,
        ))
    }

    /// Whether the user typed nothing since the last save.
    pub(super) fn is_unchanged(&self) -> bool {
        let last = self.last.as_ref();
        last.is_some_and(|last| last.content == self.content())
    }

    /// Whether this asks for the first save as sent, before a request.
    pub(super) fn is_to_be_sent(&self) -> bool {
        self.stage == DraftStage::Sent && self.last_stage() != Some(&DraftStage::Sent)
    }

    pub(super) fn last_stage(&self) -> Option<&DraftStage> {
        self.last.as_ref().map(|last| &last.stage)
    }

    /// This draft, now that an earlier state of it was saved. What was typed since
    /// stays, but the stage is the saved one. Wait for a save to end before the
    /// next one, and before the story is sent: the mark may change.
    #[must_use]
    pub fn after(&self, saved: &Saved) -> Self {
        let last = LastSave {
            revision: saved.revision,
            stage: saved.stage.clone(),
            content: saved.content,
        };
        Self {
            id: saved.id,
            mark: saved.mark,
            stage: saved.stage.clone(),
            tries: saved.tries.clone(),
            last: Some(last),
            ..self.clone()
        }
    }

    /// This draft with what the user sees in the other one. For a draft that the
    /// store kept while the user typed on.
    #[must_use]
    pub fn with_typed(&self, typed: &Self) -> Self {
        Self {
            project: typed.project.clone(),
            kind: typed.kind.clone(),
            title: typed.title.clone(),
            text: typed.text.clone(),
            fields: typed.fields.clone(),
            ..self.clone()
        }
    }

    /// This draft as it is on disk after a save with this revision.
    pub(super) fn saved_as(self, revision: Uuid) -> Self {
        let last = LastSave {
            revision,
            stage: self.stage.clone(),
            content: self.content(),
        };
        Self {
            last: Some(last),
            ..self
        }
    }
}

fn hash(value: &impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

#[cfg(test)]
#[path = "draft_tests.rs"]
mod tests;
