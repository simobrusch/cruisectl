//! Remembers which drafts became stories, for windows that still have them open.

use std::fs;
use std::io::ErrorKind;

use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::ai::{AiPart, note_hash};
use super::draft::Draft;
use super::remove::content_of;
use super::store::{DraftError, DraftStore};
use crate::domain::{JiraAccount, StoryKey};

/// Without an ending, so that nobody takes it for a draft.
const NAME: &str = "finished";
/// A window that was open for longer only doesn't hear the key any more: without
/// its draft, nothing is sent anyway.
const MEMORY: SignedDuration = SignedDuration::from_hours(30 * 24);

/// For how long the same note most likely means the same story.
const SAME_NOTE: SignedDuration = SignedDuration::from_hours(24);

/// Where an AI story came from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Origin {
    account: Option<JiraAccount>,
    project: String,
    /// See [`note_hash`].
    note: String,
}

/// A draft that is a story now.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Finished {
    /// Of the draft.
    pub id: Uuid,
    pub key: StoryKey,
    at: Timestamp,
    /// What Jira got.
    content: u64,
    /// Goes with the story in Jira, to be sure that it is this one.
    #[serde(default)]
    pub mark: Option<Uuid>,
    /// `None` without an AI.
    #[serde(default)]
    origin: Option<Origin>,
}

impl Finished {
    /// `mark` is that of the try that made the story.
    pub fn new(draft: &Draft, mark: Uuid, key: StoryKey, now: Timestamp) -> Self {
        let origin = draft.ai.as_ref().map(|ai| Origin {
            account: draft.account.clone(),
            project: draft.project.clone(),
            note: note_hash(&ai.note),
        });
        Self {
            origin,
            id: draft.id,
            key,
            at: now,
            mark: Some(mark),
            content: content_of(draft, mark).unwrap_or_else(|| draft.content()),
        }
    }

    /// Whether an AI wrote it from the note of this draft, in the same project and
    /// not long ago.
    pub fn is_from_note_of(&self, draft: &Draft, now: Timestamp) -> bool {
        let is_same = |(origin, ai): (&Origin, &AiPart)| {
            origin.account == draft.account
                && origin.project == draft.project
                && origin.note == note_hash(&ai.note)
        };
        self.is_new(now)
            && self
                .origin
                .as_ref()
                .zip(draft.ai.as_ref())
                .is_some_and(is_same)
    }

    fn is_new(&self, now: Timestamp) -> bool {
        now.duration_since(self.at) < SAME_NOTE
    }

    /// Whether its note doesn't count any more, but is still known.
    pub fn has_old_note(&self, now: Timestamp) -> bool {
        self.origin.is_some() && !self.is_new(now)
    }

    /// The same without its note. For a story that is gone.
    #[must_use]
    pub fn without_origin(&self) -> Self {
        Self {
            origin: None,
            ..self.clone()
        }
    }

    /// Both lists in one, the oldest first. If both have a draft, `known` is right.
    /// A short note could be guessed from its hash, so that goes as soon as it is
    /// of no use.
    pub fn merged(known: &[Self], others: Vec<Self>, now: Timestamp) -> Vec<Self> {
        let is_other = |one: &Self| known.iter().all(|known| known.id != one.id);
        let others = others.into_iter().filter(is_other);
        let all = others.chain(known.iter().cloned());
        let all = all.map(|one| {
            if one.has_old_note(now) {
                one.without_origin()
            } else {
                one
            }
        });
        let mut all: Vec<Self> = all.collect();
        all.sort_by_key(|one| one.at);
        all
    }

    /// Whether Jira has all of this text.
    pub fn has_text_of(&self, draft: &Draft) -> bool {
        self.content == draft.content()
    }
}

impl DraftStore {
    /// The drafts that became stories in the last weeks. Blocks.
    pub fn finished(&self) -> Result<Vec<Finished>, DraftError> {
        let path = self.folder.join(NAME);
        let bytes = match fs::read(&path) {
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
            read => read.map_err(|error| error.to_string()),
        };
        let found = bytes.and_then(|bytes| {
            serde_json::from_slice::<Vec<Finished>>(&bytes).map_err(|error| error.to_string())
        });
        let found = found.map_err(|reason| DraftError::Finished { path, reason })?;
        let now = self.now();
        let is_new = |one: &Finished| now.duration_since(one.at) < MEMORY;
        Ok(found.into_iter().filter(is_new).collect())
    }

    /// Call this before [`DraftStore::created`]. Blocks like
    /// [`DraftStore::save`].
    pub fn remember(&self, finished: &Finished) -> Result<(), DraftError> {
        self.merge_finished(std::slice::from_ref(finished))?;
        Ok(())
    }

    /// Adds these to the list on disk and returns all of it. If the list can't be
    /// read, it stays as it is. Blocks like [`DraftStore::save`].
    pub fn merge_finished(&self, known: &[Finished]) -> Result<Vec<Finished>, DraftError> {
        let _lock = self.lock()?;
        let all = Finished::merged(known, self.finished()?, self.now());
        self.write_finished(&all)?;
        Ok(all)
    }

    fn write_finished(&self, all: &[Finished]) -> Result<(), DraftError> {
        let bytes = serde_json::to_vec_pretty(all)?;
        let path = self.folder.join(NAME);
        self.replace(&path, &path.with_extension("new"), &bytes)
            .map_err(|source| self.file_error(source))
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;
    use crate::paths::{Folders, Paths, Profile};
    use crate::story_draft::Template;

    #[test]
    fn finished_drafts_are_remembered_for_some_weeks_and_never_listed() {
        let home = tempfile::tempdir().expect("temp dir");
        let folders = Folders {
            config: home.path().join("config"),
            data: home.path().join("data"),
            runtime: None,
            temp: home.path().join("temp"),
        };
        let store = DraftStore::new(&Paths::in_folders(&folders, 501, &Profile::demo()));
        let finished_now = || store.finished().expect("readable");
        assert_eq!(finished_now(), []);
        let draft = |title: &str| Draft {
            title: title.into(),
            ..Draft::new("PAY", "Story", &Template::default())
        };
        let (one, two) = (draft("One"), draft("Two"));
        let finished = |draft: &Draft, key: &str| {
            Finished::new(draft, draft.mark, StoryKey(key.into()), store.now())
        };
        let (first, second) = (finished(&one, "PAY-1"), finished(&two, "PAY-2"));
        // A crash left this.
        store.remember(&first).expect("saved");
        fs::write(store.folder.join("finished.new"), "half").expect("written");
        store.remember(&second).expect("saved");

        let found = finished_now();
        assert_eq!(found, [first, second]);
        assert!(found[0].has_text_of(&one) && !found[0].has_text_of(&two));
        let drafts = store.all().expect("readable");
        assert!(drafts.drafts.is_empty() && drafts.unreadable.is_empty());
        let file = fs::metadata(store.folder.join(NAME)).expect("the file");
        assert_eq!(file.permissions().mode() & 0o777, 0o600);

        let weeks = 31 * 24 * 60 * 60;
        store
            .ahead
            .store(weeks, std::sync::atomic::Ordering::Relaxed);
        assert_eq!(finished_now(), []);
        store.ahead.store(0, std::sync::atomic::Ordering::Relaxed);
        fs::write(store.folder.join(NAME), "broken").expect("written");
        assert!(store.finished().is_err());
        // Nobody writes over what can't be read.
        let error = store.remember(&found[0]).expect_err("unreadable");
        let start = "Could not read which drafts became stories";
        assert!(error.to_string().starts_with(start), "{error}");
        let text = fs::read_to_string(store.folder.join(NAME)).expect("readable");
        assert_eq!(text, "broken");
    }
}
