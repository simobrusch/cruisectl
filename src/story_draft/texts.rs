//! Texts for GitHub that aren't there yet, beside the drafts of new stories and
//! kept in the same way.

use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::record::{LARGEST, Unread, Version, bytes_of};
use super::store::{DraftError, DraftStore, PARTIAL, UnreadableDraft};
use crate::domain::KeptText;
use crate::paths::create_private_dir;

const FOLDER: &str = "github";
/// Raise it whenever [`KeptText`] changes.
const VERSION: u64 = 1;

#[derive(Serialize, Deserialize)]
struct Record {
    version: u64,
    profile: String,
    text: KeptText,
}

#[derive(Debug, Default)]
pub struct Texts {
    /// Newest first.
    pub texts: Vec<KeptText>,
    pub unreadable: Vec<UnreadableDraft>,
}

impl DraftStore {
    /// Blocks like [`DraftStore::save`]. An older text with this ID is replaced.
    pub fn keep_text(&self, text: &KeptText) -> Result<(), DraftError> {
        let bytes = serde_json::to_vec_pretty(&Record {
            version: VERSION,
            profile: self.profile.clone(),
            text: text.clone(),
        })?;
        if bytes.len() as u64 > LARGEST {
            return Err(DraftError::TooLarge);
        }
        let _lock = self.lock()?;
        let folder = self.texts_folder();
        create_private_dir(&folder).map_err(|source| DraftError::Folder {
            path: folder.clone(),
            source,
        })?;
        let partial = folder.join(format!(".{}{PARTIAL}", text.id));
        self.replace(&self.text_path(text.id), &partial, &bytes)
            .map_err(|source| self.file_error(source))
    }

    /// Does nothing if there is none. Blocks like [`DraftStore::save`].
    pub fn drop_text(&self, id: Uuid) -> Result<(), DraftError> {
        let _lock = self.lock()?;
        match fs::remove_file(self.text_path(id)) {
            Err(error) if error.kind() != ErrorKind::NotFound => Err(self.file_error(error)),
            _ => Ok(()),
        }
    }

    /// All texts of this profile. Blocks.
    pub fn texts(&self) -> Result<Texts, DraftError> {
        let folder = self.texts_folder();
        let entries = match fs::read_dir(&folder) {
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Texts::default()),
            entries => entries.and_then(Iterator::collect::<io::Result<Vec<_>>>),
        };
        let entries = entries.map_err(|source| DraftError::Folder {
            path: folder,
            source,
        })?;
        let mut found = Texts::default();
        for path in entries.into_iter().map(|entry| entry.path()) {
            // The rest is what a crash left of a save, and the text is in the window.
            if path.extension() != Some("json".as_ref()) {
                continue;
            }
            match self.read_text(&path) {
                Ok(text) => found.texts.push(text),
                Err(Unread::Gone) => {}
                Err(Unread::Bad(reason)) => {
                    found.unreadable.push(UnreadableDraft { path, reason });
                }
            }
        }
        found.texts.sort_by_key(|text| std::cmp::Reverse(text.at));
        found.unreadable.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(found)
    }

    fn read_text(&self, path: &Path) -> Result<KeptText, Unread> {
        let bytes = bytes_of(path)?;
        let damaged = |error: serde_json::Error| Unread::Bad(format!("It is damaged: {error}."));
        let version = serde_json::from_slice::<Version>(&bytes).map_err(damaged)?;
        if version.version > VERSION {
            let reason = "It was made by a newer cruisectl. Please update.";
            return Err(Unread::Bad(reason.into()));
        }
        let record: Record = serde_json::from_slice(&bytes).map_err(damaged)?;
        if record.profile != self.profile {
            return Err(Unread::Bad("It belongs to another profile.".into()));
        }
        if path != self.text_path(record.text.id) {
            return Err(Unread::Bad("Its name doesn't fit the text in it.".into()));
        }
        Ok(record.text)
    }

    fn texts_folder(&self) -> PathBuf {
        self.folder.join(FOLDER)
    }

    fn text_path(&self, id: Uuid) -> PathBuf {
        self.texts_folder().join(format!("{id}.json"))
    }
}

#[cfg(test)]
#[path = "texts_tests.rs"]
mod tests;
