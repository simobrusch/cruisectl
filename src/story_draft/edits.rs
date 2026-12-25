//! Keeps on disk what the user changed in a story, until Jira has it.
//!
//! The file also has the story as it was when the user began. Without that,
//! nobody could tell what somebody else changed since.

use std::collections::HashSet;
use std::fs::{self, OpenOptions};
use std::io::{self, ErrorKind};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::order::{Order, Place};
use super::record::write_through;
use crate::domain::{JiraAccount, Notice, OpenStory, StoryChange, StoryInput};
use crate::paths::{Paths, create_private_dir};

/// Raise it whenever [`StoryEdit`] or a type in it changes.
const VERSION: u64 = 1;
/// Of a file that isn't complete yet.
const PARTIAL: &str = "partial";
/// How long a story that was only opened is remembered. A window can still have
/// it open, also over weeks: a closed one forgets it by itself.
const UNTOUCHED: SignedDuration = SignedDuration::from_hours(24 * 60);

/// A story that is open for editing.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StoryEdit {
    pub id: Uuid,
    /// The edits that this one goes on with. A text of the user's editor can still
    /// name one of them.
    pub was: Vec<Uuid>,
    /// Who edits it. Nobody else may see it or send it.
    pub account: Option<JiraAccount>,
    /// As it was in Jira when the user began.
    pub story: OpenStory,
    /// As it should be.
    pub input: StoryInput,
    /// Names what was typed, so that a window with an older text is noticed.
    pub version: Uuid,
    pub state: EditState,
    /// What the change replaced of others, until the user has seen it.
    pub to_show: Option<Notice>,
    /// Whether a change of it whose answer got lost can still arrive, although Jira
    /// didn't have it. Nothing that is typed since changes that.
    pub may_arrive: bool,
    pub since: Timestamp,
}

/// How far an edit is on its way to Jira.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum EditState {
    Writing,
    /// Sent, and nobody knows yet whether Jira has it. This is saved before the
    /// request: only then does it survive a crash during it.
    Sent(Box<StoryChange>),
    /// Why it isn't in Jira, or not all of it.
    NotSaved(String),
    /// Jira has all of it. It only stays for what the user has to see.
    Saved,
}

impl StoryEdit {
    /// Whether there is something that Jira doesn't have, as far as is known, or
    /// that the user hasn't seen, or a warning to give. A field that is locked by
    /// now counts too: nobody may forget what the user typed there.
    pub fn is_changed(&self) -> bool {
        let is_sent = matches!(self.state, EditState::Sent(_));
        is_sent || self.to_show.is_some() || self.may_arrive || self.has_text()
    }

    /// Whether the user wants something else than the story had.
    pub fn has_text(&self) -> bool {
        self.state != EditState::Saved && !self.story.differs(&self.input).is_empty()
    }

    /// Whether this is the edit with that ID, or goes on with it.
    pub fn is_from(&self, id: Uuid) -> bool {
        self.id == id || self.was.contains(&id)
    }
}

#[derive(Serialize, Deserialize)]
struct Record {
    version: u64,
    edit: StoryEdit,
}

#[derive(Deserialize)]
struct Version {
    version: u64,
}

/// The edits of one profile. All functions block.
#[derive(Clone, Debug)]
pub struct EditStore {
    folder: PathBuf,
    order: Order,
}

impl EditStore {
    pub fn new(paths: &Paths) -> Self {
        Self {
            folder: paths.data_dir.join("edits"),
            order: Order::default(),
        }
    }

    #[cfg(test)]
    pub(crate) fn folder(&self) -> &Path {
        &self.folder
    }

    /// The disk hangs until this is dropped.
    #[cfg(test)]
    pub(crate) fn hang(&self) -> std::sync::mpsc::Sender<()> {
        self.order.hang()
    }

    /// Ends once one more than now waits for the disk, for longer than anyone waits
    /// for it.
    #[cfg(test)]
    pub(crate) fn until_too_late(&self) -> impl Future<Output = ()> {
        let order = self.order.clone();
        // At once, not when somebody polls it: the next one can be there by then.
        let count = order.count();
        async move {
            while order.count() == count {
                tokio::task::yield_now().await;
            }
            tokio::time::advance(std::time::Duration::from_secs(16)).await;
        }
    }

    /// Removes everything, for the demo.
    pub fn clear(&self) -> io::Result<()> {
        match fs::remove_dir_all(&self.folder) {
            Err(error) if error.kind() != ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }

    /// Writes a new file and gives it the name of the old one, so a crash leaves
    /// one of the two.
    pub fn save(&self, edit: &StoryEdit) -> Result<(), String> {
        let record = Record {
            version: VERSION,
            edit: edit.clone(),
        };
        let bytes = serde_json::to_vec_pretty(&record).map_err(|error| error.to_string())?;
        self.order.next(edit.id, || {
            self.write(edit.id, &bytes)
                .map_err(|error| format!("Could not save the change on this computer: {error}."))
        })
    }

    fn write(&self, id: Uuid, bytes: &[u8]) -> io::Result<()> {
        create_private_dir(&self.folder)?;
        let (path, partial) = (self.path(id), self.folder.join(format!("{id}.{PARTIAL}")));
        remove(&partial)?;
        let mut options = OpenOptions::new();
        options.write(true).create_new(true).mode(0o600);
        let mut file = options.open(&partial)?;
        let written = write_through(&mut file, bytes).and_then(|()| fs::rename(&partial, &path));
        if written.is_err() {
            // The first error is the one that the user needs.
            let _ = fs::remove_file(&partial);
            return written;
        }
        // Without this, a power failure can bring back the old one.
        if let Err(error) = fs::File::open(&self.folder).and_then(|folder| folder.sync_all()) {
            tracing::warn!("could not make sure that an edit lasts: {}", error.kind());
        }
        Ok(())
    }

    pub fn remove(&self, id: Uuid) -> Result<(), String> {
        self.remove_at(self.order.place(), id)
    }

    /// Also those that it goes on with. They go first: they are still there if it was
    /// never saved, and without it, they would come back at the next start.
    pub fn remove_with_older(&self, edit: &StoryEdit) -> Result<(), String> {
        let place = self.order.place();
        let mut older = edit.was.iter();
        older.try_for_each(|old| self.remove_at(place, *old))?;
        self.remove_at(place, edit.id)
    }

    fn remove_at(&self, place: Place, id: Uuid) -> Result<(), String> {
        self.order.at(place, id, || {
            remove(&self.path(id)).map_err(|error| {
                format!("Could not remove the change from this computer: {error}.")
            })
        })
    }

    /// All edits, the oldest first, and why others can't be read. Forgets stories
    /// that were opened long ago and never changed, and edits that another one goes
    /// on with: a crash came before those were removed.
    pub fn all(&self) -> (Vec<StoryEdit>, Vec<String>) {
        let (mut edits, mut problems) = (Vec::new(), Vec::new());
        for entry in fs::read_dir(&self.folder).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.extension() != Some("json".as_ref()) {
                continue;
            }
            match read(&path) {
                Ok(edit) => edits.push(edit),
                Err(why) => problems.push(format!(
                    "cruisectl can't read a change of a story. {why} It's in {}.",
                    path.display()
                )),
            }
        }
        let went_on: HashSet<Uuid> = edits.iter().flat_map(|edit| edit.was.clone()).collect();
        let is_old = |edit: &StoryEdit| {
            let age = Timestamp::now().duration_since(edit.since);
            went_on.contains(&edit.id) || !edit.is_changed() && age > UNTOUCHED
        };
        let (old, mut edits): (Vec<_>, Vec<_>) = edits.into_iter().partition(is_old);
        for edit in old {
            if let Err(why) = self.remove(edit.id) {
                tracing::warn!("{why}");
            }
        }
        edits.sort_by_key(|edit| edit.since);
        (edits, problems)
    }

    fn path(&self, id: Uuid) -> PathBuf {
        self.folder.join(format!("{id}.json"))
    }
}

fn read(path: &Path) -> Result<StoryEdit, String> {
    let bytes = fs::read(path).map_err(|error| format!("{error}."))?;
    let damaged = |error: serde_json::Error| format!("It is damaged: {error}.");
    let version: Version = serde_json::from_slice(&bytes).map_err(damaged)?;
    if version.version > VERSION {
        return Err("It was made by a newer cruisectl. Please update.".into());
    }
    let record: Record = serde_json::from_slice(&bytes).map_err(damaged)?;
    Ok(record.edit)
}

fn remove(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

#[cfg(test)]
#[path = "edits_tests.rs"]
mod tests;
