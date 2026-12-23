//! Keeps what was typed in this window when its draft can't take the place of
//! the one on disk.

use std::fs::{self, File};
use std::path::PathBuf;

use uuid::Uuid;

use super::draft::Draft;
use super::plan::{OnDisk, apart};
use super::store::{DraftError, DraftStore};

/// The whole file of a save that ended itself but not the program, which tries it
/// again now. The file goes once its text is written.
pub(super) struct Rest {
    pub path: PathBuf,
    /// Of the draft that the file would become. If the new try needs an ID, it
    /// takes this one, so that a crash after it can't leave two drafts.
    pub id: Uuid,
}

impl DraftStore {
    /// Stops a save, but not before the text is safe.
    pub(super) fn stop(
        &self,
        draft: &Draft,
        on_disk: OnDisk,
        rest: Option<Rest>,
        lock: &File,
    ) -> DraftError {
        let is_safe = on_disk.has_text_of(draft);
        let other = on_disk.into_draft();
        match self.keep(draft, is_safe, rest, lock) {
            Ok(kept) => DraftError::Changed { other, kept },
            Err(source) => not_kept(other, source),
        }
    }

    /// Writes this version as a draft of its own, unless its text is safe already.
    pub(super) fn keep(
        &self,
        draft: &Draft,
        is_safe: bool,
        rest: Option<Rest>,
        lock: &File,
    ) -> Result<Option<Box<Draft>>, DraftError> {
        if is_safe {
            self.release(rest, lock);
            return Ok(None);
        }
        let kept = apart(draft, copy_id(rest.as_ref()));
        let revision = Uuid::new_v4();
        self.put(kept.clone(), revision, lock)?;
        discard(rest);
        Ok(Some(Box::new(kept.saved_as(revision))))
    }

    /// Nothing was written, so the file is like any other that is left.
    pub(super) fn release(&self, rest: Option<Rest>, lock: &File) {
        if let Some(rest) = rest {
            self.recover_or_warn(&rest.path, lock);
        }
    }
}

/// The text of the file is written now.
pub(super) fn discard(rest: Option<Rest>) {
    if let Some(Err(error)) = rest.map(|rest| fs::remove_file(rest.path)) {
        tracing::warn!("what is left of a save stays: {}", error.kind());
    }
}

/// For a copy that a save makes.
pub(super) fn copy_id(rest: Option<&Rest>) -> Uuid {
    rest.map_or_else(Uuid::new_v4, |rest| rest.id)
}

pub(super) fn not_kept(other: Option<Box<Draft>>, source: DraftError) -> DraftError {
    let source = Box::new(source);
    DraftError::NotKept { other, source }
}
