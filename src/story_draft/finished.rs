//! Remembers which drafts became stories, for windows that still have them open.

use std::fs;
use std::io::ErrorKind;

use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::draft::Draft;
use super::remove::content_of;
use super::store::{DraftError, DraftStore};
use crate::domain::StoryKey;

/// Without an ending, so that nobody takes it for a draft.
const NAME: &str = "finished";
/// A window that was open for longer only doesn't hear the key any more: without
/// its draft, nothing is sent anyway.
const MEMORY: SignedDuration = SignedDuration::from_hours(30 * 24);

/// A draft that is a story now.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Finished {
    /// Of the draft.
    pub id: Uuid,
    pub key: StoryKey,
    at: Timestamp,
    /// What Jira got.
    content: u64,
}

impl Finished {
    /// `mark` is that of the try that made the story.
    pub fn new(draft: &Draft, mark: Uuid, key: StoryKey, now: Timestamp) -> Self {
        Self {
            id: draft.id,
            key,
            at: now,
            content: content_of(draft, mark).unwrap_or_else(|| draft.content()),
        }
    }

    /// Whether Jira has all of this text.
    pub fn has_text_of(&self, draft: &Draft) -> bool {
        self.content == draft.content()
    }
}

impl DraftStore {
    /// The drafts that became stories in the last weeks. Blocks.
    pub fn finished(&self) -> Vec<Finished> {
        let read = fs::read(self.folder.join(NAME));
        let bytes = match read {
            Err(error) if error.kind() == ErrorKind::NotFound => return Vec::new(),
            read => read.map_err(|error| error.to_string()),
        };
        let found = bytes.and_then(|bytes| {
            serde_json::from_slice::<Vec<Finished>>(&bytes).map_err(|error| error.to_string())
        });
        let found = found.unwrap_or_else(|why| {
            tracing::warn!("could not read which drafts became stories: {why}");
            Vec::new()
        });
        let now = self.now();
        let is_new = |one: &Finished| now.duration_since(one.at) < MEMORY;
        found.into_iter().filter(is_new).collect()
    }

    /// Call this before [`DraftStore::created`]. Blocks like
    /// [`DraftStore::save`].
    pub fn remember(&self, finished: &Finished) -> Result<(), DraftError> {
        let _lock = self.lock()?;
        let others = self.finished().into_iter();
        let others = others.filter(|one| one.id != finished.id);
        let all: Vec<Finished> = others.chain([finished.clone()]).collect();
        let bytes = serde_json::to_vec_pretty(&all)?;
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
        assert_eq!(store.finished(), []);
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

        let found = store.finished();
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
        assert_eq!(store.finished(), []);
        store.ahead.store(0, std::sync::atomic::Ordering::Relaxed);
        fs::write(store.folder.join(NAME), "broken").expect("written");
        assert_eq!(store.finished(), []);
    }
}
