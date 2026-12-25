//! Removes drafts, but never a text that is nowhere else.

use std::fs::{self, File};
use std::io::ErrorKind;

use uuid::Uuid;

use super::draft::Draft;
use super::keep::{discard, not_kept};
use super::plan::OnDisk;
use super::record::{Unread, read};
use super::stage::DraftStage;
use super::store::{DraftError, DraftStore, UnreadableDraft, is_listed};

/// What became of a draft that was to be removed.
#[derive(Clone, Debug, PartialEq)]
#[must_use = "the user has to know of a draft that stays"]
pub enum Removal {
    Gone,
    /// At least one of these stays, since its text is another one.
    Kept {
        /// What was typed in this window. Go on with it, and if the user typed on
        /// meanwhile, use [`Draft::with_typed`].
        kept: Option<Box<Draft>>,
        /// What another window made of the draft.
        other: Option<Box<Draft>>,
    },
}

impl Removal {
    fn of(kept: Option<Box<Draft>>, other: Option<Box<Draft>>) -> Self {
        match (&kept, &other) {
            (None, None) => Self::Gone,
            _ => Self::Kept { kept, other },
        }
    }
}

impl DraftStore {
    /// Removes a draft that is a story in Jira now, found by this mark or just
    /// created with it. What was typed since that try is not in the story, so it
    /// stays as a new draft, also if it wasn't saved so far: give the version that
    /// is on screen. If this fails or never runs, the draft stays sent and is
    /// found again. With [`DraftError::NotKept`] the text is only in memory.
    ///
    /// Blocks like [`DraftStore::save`].
    pub fn created(&self, draft: &Draft, mark: Uuid) -> Result<Removal, DraftError> {
        let lock = self.lock()?;
        let mut rest = self.recover_before(draft, &lock);
        let on_disk = self.on_disk(draft.id);
        let sent = content_of(draft, mark);
        let is_story = sent == Some(draft.content());
        if is_story {
            // Jira has its text.
            discard(rest.take());
        }
        let is_safe = is_story || on_disk.has_text_of(draft);
        let is_ours = on_disk.is_known_to(draft);
        let there = match on_disk {
            // The next version of the same draft, so one is enough.
            OnDisk::Readable(there) if is_ours => {
                let ours = there.with_typed(draft);
                let kept = self.without_story(ours, !is_safe, mark, &lock);
                let kept = kept.map_err(|source| {
                    if is_safe {
                        source
                    } else {
                        not_kept(Some(there), source)
                    }
                })?;
                if is_safe {
                    self.release(rest, &lock);
                } else {
                    discard(rest);
                }
                return Ok(Removal::of(kept, None));
            }
            OnDisk::Unreadable if is_story => return Err(changed(None)),
            OnDisk::Unreadable => return Err(self.stop(draft, on_disk, rest, &lock)),
            OnDisk::Readable(there) => Some(there),
            OnDisk::Nothing => None,
        };
        let other = match there {
            Some(there) => self.without_story(*there, false, mark, &lock)?,
            None => None,
        };
        match self.keep(draft, is_safe, rest, &lock) {
            Ok(kept) => Ok(Removal::of(kept, other)),
            Err(source) => Err(not_kept(other, source)),
        }
    }

    /// What stays of a draft on disk now that this mark is a story. `is_new` if the
    /// disk doesn't have this version yet.
    fn without_story(
        &self,
        draft: Draft,
        is_new: bool,
        mark: Uuid,
        lock: &File,
    ) -> Result<Option<Box<Draft>>, DraftError> {
        match content_of(&draft, mark) {
            Some(sent) if sent == draft.content() => {
                self.delete(draft.id)?;
                return Ok(None);
            }
            None if !is_new => return Ok(Some(Box::new(draft))),
            _ => {}
        }
        let left = without_try(&draft, mark);
        let revision = Uuid::new_v4();
        self.put(left.clone(), revision, lock)?;
        Ok(Some(Box::new(left.saved_as(revision))))
    }

    /// Removes a draft that the user doesn't want, with what is left of saves of
    /// it that can't be read. If another window changed its text, it stays as it
    /// is. Use [`DraftStore::created`] for one that is a story.
    ///
    /// Blocks like [`DraftStore::save`].
    pub fn remove(&self, draft: &Draft) -> Result<Removal, DraftError> {
        #[cfg(test)]
        while self.keeps_all.load(std::sync::atomic::Ordering::SeqCst) {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        let lock = self.lock()?;
        self.recover(&lock);
        let there = self.readable(draft.id)?;
        let last = draft.last.as_ref().map(|last| last.content);
        let is_seen = |there: &Draft| Some(there.content()) == last || there.has_content_of(draft);
        match there {
            Some(there) if !is_seen(&there) => {
                return Ok(Removal::of(None, Some(there)));
            }
            _ => {}
        }
        self.remove_leftovers(draft.id)
            .map_err(|source| self.file_error(source))?;
        self.delete(draft.id)?;
        Ok(Removal::Gone)
    }

    /// Deletes a file that [`DraftStore::all`] couldn't read. It may hold typed
    /// text, so only do this if the user asks for it. Fails if it is no such file
    /// any more.
    ///
    /// Blocks like [`DraftStore::save`].
    pub fn discard_unreadable(&self, file: &UnreadableDraft) -> Result<(), DraftError> {
        let _lock = self.lock()?;
        let path = &file.path;
        let is_ours = path.parent() == Some(&*self.folder) && is_listed(path);
        let other = match read(path, &self.profile) {
            Err(Unread::Bad(_)) if is_ours => {
                return fs::remove_file(path).map_err(|source| self.file_error(source));
            }
            Err(Unread::Gone) => return Ok(()),
            Err(Unread::Bad(_)) => None,
            Ok(record) => Some(Box::new(record.draft)),
        };
        Err(changed(other))
    }

    fn readable(&self, id: Uuid) -> Result<Option<Box<Draft>>, DraftError> {
        match self.on_disk(id) {
            OnDisk::Nothing => Ok(None),
            OnDisk::Readable(there) => Ok(Some(there)),
            OnDisk::Unreadable => Err(changed(None)),
        }
    }

    fn delete(&self, id: Uuid) -> Result<(), DraftError> {
        match fs::remove_file(self.path(id)) {
            Err(source) if source.kind() != ErrorKind::NotFound => Err(self.file_error(source)),
            _ => Ok(()),
        }
    }
}

/// What was sent with this mark.
pub(super) fn content_of(draft: &Draft, mark: Uuid) -> Option<u64> {
    let found = draft.tries.iter().find(|one| one.mark == mark);
    found.map(|found| found.content)
}

fn changed(other: Option<Box<Draft>>) -> DraftError {
    DraftError::Changed { other, kept: None }
}

/// What is left of a draft once the story with this mark has what was sent.
fn without_try(draft: &Draft, mark: Uuid) -> Draft {
    let tries = draft.tries.iter().filter(|one| one.mark != mark);
    let left = Draft {
        tries: tries.cloned().collect(),
        ..draft.clone()
    };
    if draft.stage == DraftStage::Sent && draft.mark != mark {
        // Another try is still open.
        return left;
    }
    Draft {
        mark: Uuid::new_v4(),
        stage: DraftStage::Writing,
        ..left
    }
}
