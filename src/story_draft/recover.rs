//! Finds what is left of saves that crashed.
//!
//! All of this needs the lock: without it the file may belong to a save that is
//! still running.

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};

use jiff::Timestamp;
use uuid::Uuid;

use super::draft::Draft;
use super::keep::Rest;
use super::plan::as_copy;
use super::record::{Record, Unread, encode, read_as};
use super::stage::until;
use super::store::{DraftError, DraftStore, PARTIAL};

/// Of what is left of a draft. It ends like a draft, so it is found and named.
const UNFINISHED: &str = "unfinished";

impl DraftStore {
    /// Turns whole files into drafts and gives the others a name under which
    /// the user hears of them. What fails stays for the next time.
    pub(super) fn recover(&self, lock: &File) {
        self.recover_all(None, lock);
    }

    /// The same before a draft is written. Leaves out the file of an earlier try
    /// of that and returns it.
    pub(super) fn recover_before(&self, coming: &Draft, lock: &File) -> Option<Rest> {
        self.recover_all(Some(coming), lock)
    }

    fn recover_all(&self, coming: Option<&Draft>, lock: &File) -> Option<Rest> {
        for path in self.files(is_partial) {
            self.remove_unfinished_copies(&path);
        }
        self.remove_repeated();
        let mut rest = None;
        for path in self.files(is_partial) {
            match coming.and_then(|coming| self.earlier_try(&path, coming)) {
                None => self.recover_or_warn(&path, lock),
                // One is enough.
                Some(_) if rest.is_some() => drop(fs::remove_file(&path)),
                Some(id) => rest = Some(Rest { path, id }),
            }
        }
        rest
    }

    pub(super) fn recover_or_warn(&self, path: &Path, lock: &File) {
        if let Err(error) = self.recover_one(path, lock) {
            tracing::warn!("could not recover a draft: {error}");
        }
    }

    /// The ID of the draft that this file would become, if it is what is to be
    /// written now.
    fn earlier_try(&self, path: &Path, coming: &Draft) -> Option<Uuid> {
        let draft = self.would_be(path)?;
        let is_new = !exists(&self.path(draft.id));
        (is_new && draft.adds_nothing_to(coming)).then_some(draft.id)
    }

    /// The draft that this file would become.
    fn would_be(&self, path: &Path) -> Option<Draft> {
        let left = self.read_partial(path)?.ok()?;
        let id = left.draft.id;
        if exists(&self.path(id)) {
            as_copy(&left.draft, &self.on_disk(id), left.revision)
        } else {
            Some(left.draft)
        }
    }

    /// A save that was tried a few times leaves the same draft as often.
    fn remove_repeated(&self) {
        let mut others: Vec<(String, Draft)> = Vec::new();
        for path in self.files(is_partial) {
            let (id, Some(draft)) = (stem(&path), self.would_be(&path)) else {
                continue;
            };
            let is_same = |(other_id, other): &(String, Draft)| {
                *other_id == id && draft.adds_nothing_to(other)
            };
            if others.iter().any(is_same) {
                // Else there are two drafts, which is no loss.
                let _ = fs::remove_file(&path);
            } else {
                others.push((id, draft));
            }
        }
    }

    /// An earlier recovery may have crashed while it copied this whole file. Then
    /// what it wrote holds nothing new.
    fn remove_unfinished_copies(&self, path: &Path) {
        if let Some(Ok(left)) = self.read_partial(path) {
            let copy = left.revision.to_string();
            for path in self.files(|name| is_partial(name) && stem(Path::new(name)) == copy) {
                // Else it is a draft of its own.
                let _ = fs::remove_file(path);
            }
        }
    }

    /// `None` if its name has no ID.
    fn read_partial(&self, path: &Path) -> Option<Result<Record, Unread>> {
        let name = stem(path);
        let id = Uuid::parse_str(&name).ok();
        let id = id.filter(|id| id.to_string() == name)?;
        Some(read_as(path, &self.profile, Some(id)))
    }

    fn recover_one(&self, path: &Path, lock: &File) -> Result<(), DraftError> {
        let file_error = |source| self.file_error(source);
        let is_empty = path
            .symlink_metadata()
            .is_ok_and(|file| file.is_file() && file.len() == 0);
        if is_empty {
            return fs::remove_file(path).map_err(file_error);
        }
        let (left, revision) = match self.read_partial(path) {
            Some(Ok(left)) => (left.draft, left.revision),
            Some(Err(Unread::Gone)) => return Ok(()),
            Some(Err(Unread::Bad(_))) | None => {
                return fs::rename(path, self.unfinished(&stem(path))).map_err(file_error);
            }
        };
        let target = self.path(left.id);
        if !exists(&target) {
            return fs::rename(path, target).map_err(file_error);
        }
        // Every save has its own revision. As the ID of the copy, it tells the next
        // recovery that this one came that far.
        let is_copied = exists(&self.path(revision));
        let copy = as_copy(&left, &self.on_disk(left.id), revision);
        if let Some(copy) = copy.filter(|_| !is_copied) {
            self.put(copy, Uuid::new_v4(), lock)?;
        }
        fs::remove_file(path).map_err(file_error)
    }

    /// Corrects a try from the future, on disk too, so that its time doesn't start
    /// with every look. For other windows this is no change.
    pub(super) fn with_past_tries(&self, record: Record, now: Timestamp) -> Record {
        if record.draft.sent_at() <= Some(now) {
            return record;
        }
        let draft = Draft {
            tries: until(record.draft.tries.clone(), now),
            ..record.draft.clone()
        };
        let id = draft.id;
        let bytes = encode(
            &self.profile,
            draft.clone(),
            record.revision,
            record.saved_at,
        );
        let written = bytes.map_err(DraftError::from).and_then(|bytes| {
            self.write(id, &bytes)
                .map_err(|error| self.file_error(error))
        });
        if let Err(error) = written {
            tracing::warn!("could not correct the time of a draft: {error}");
        }
        Record { draft, ..record }
    }

    /// Removes what is left of a draft that the user doesn't want any more.
    pub(super) fn remove_leftovers(&self, id: Uuid) -> io::Result<()> {
        let id = id.to_string();
        let is_left = |name: &str| {
            let rest = name
                .strip_prefix(&id)
                .and_then(|rest| rest.strip_prefix('.'));
            is_partial(name) && stem(Path::new(name)) == id
                || rest.is_some_and(|rest| rest.starts_with(UNFINISHED))
        };
        self.files(is_left).iter().try_for_each(fs::remove_file)
    }

    /// A name that is still free.
    fn unfinished(&self, name: &str) -> PathBuf {
        let first = self.folder.join(format!("{name}.{UNFINISHED}.json"));
        if first.symlink_metadata().is_err() {
            return first;
        }
        let unique = Uuid::new_v4();
        self.folder
            .join(format!("{name}.{UNFINISHED}-{unique}.json"))
    }

    fn files(&self, wanted: impl Fn(&str) -> bool) -> Vec<PathBuf> {
        let entries = fs::read_dir(&self.folder).into_iter().flatten().flatten();
        let wanted = entries.filter(|entry| wanted(&entry.file_name().to_string_lossy()));
        let mut paths: Vec<_> = wanted.map(|entry| entry.path()).collect();
        paths.sort();
        paths
    }
}

fn is_partial(name: &str) -> bool {
    name.starts_with('.') && name.ends_with(PARTIAL)
}

fn exists(path: &Path) -> bool {
    path.symlink_metadata().is_ok()
}

/// The ID in the name of an unfinished file, up to the second dot.
fn stem(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let name = name.strip_prefix('.').unwrap_or(&name);
    name.split('.').next().unwrap_or(name).to_string()
}
