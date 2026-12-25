//! Keeps comments and logged time on disk until Jira has them.

use std::fs::{self, OpenOptions};
use std::io::{self, ErrorKind};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::editing::EditorFiles;
use super::order::Order;
use super::record::write_through;
use crate::domain::{Audience, JiraAccount, PostInput, PostKind, PostNotice, StoryKey};
use crate::paths::{Paths, create_private_dir};
use crate::ports::OpenedComment;

/// Raise it whenever [`PostDraft`] or a type in it changes.
const VERSION: u64 = 1;
/// Of a file that isn't complete yet.
const PARTIAL: &str = "partial";

/// A comment or logged time that Jira doesn't have, as far as is known.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PostDraft {
    pub id: Uuid,
    /// Who writes it. Nobody else may see it or send it.
    pub account: Option<JiraAccount>,
    pub key: StoryKey,
    pub kind: PostKind,
    /// Who will see it, as the user was told.
    pub audience: Option<Audience>,
    /// Whether `audience` came from Jira, so that a `None` means everybody.
    pub knows_readers: bool,
    /// The comment as it was in Jira when the user began to edit it.
    pub opened: Option<OpenedComment>,
    pub input: PostInput,
    /// Names what was typed, so that a window with an older text is noticed.
    pub version: Uuid,
    /// Goes with it to Jira, to find it there after a lost answer. Other words
    /// get another one, so that a mark always stands for the same words.
    pub mark: Uuid,
    pub state: PostState,
    /// Those whose answers got lost, the oldest first. Each stays until Jira
    /// surely has it.
    pub tries: Vec<PostTry>,
    /// Whether it may have been sent although no try is known: the engine that
    /// would know it ended.
    pub is_from_before: bool,
    pub since: Timestamp,
}

/// How far it is on its way to Jira.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PostState {
    Writing,
    /// Sent, and nobody knows yet whether Jira has it. This is saved before the
    /// request: only then does it survive a crash during it.
    Sent,
    /// Jira doesn't show it, although it should by now.
    Missing,
    /// Why Jira didn't take it.
    Refused(String),
    /// Jira has it, and this is all that is left: the user has to read it.
    Arrived(PostNotice),
}

impl PostDraft {
    /// Whether nobody can say yet that a try didn't arrive. Until then, nothing
    /// else is sent.
    pub fn is_unclear(&self) -> bool {
        self.tries.iter().any(|one| !one.is_missing)
    }

    pub fn notice(&self) -> Option<&PostNotice> {
        match &self.state {
            PostState::Arrived(notice) => Some(notice),
            _ => None,
        }
    }

    pub fn may_be_there(&self) -> bool {
        self.is_from_before || !self.tries.is_empty()
    }
}

/// The same words, sent once or several times.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PostTry {
    pub mark: Uuid,
    pub input: PostInput,
    /// When it was sent first, for the search.
    pub first: Timestamp,
    pub last: Timestamp,
    /// When the logged work began.
    pub started: Option<Timestamp>,
    /// Who was to see it, as the user was told.
    pub audience: Option<Audience>,
    /// Whether Jira didn't show it although it should have been there.
    pub is_missing: bool,
}

#[derive(Serialize, Deserialize)]
struct Record {
    version: u64,
    post: PostDraft,
}

#[derive(Deserialize)]
struct Version {
    version: u64,
}

/// The posts of one profile. All functions block.
#[derive(Clone, Debug)]
pub struct PostStore {
    folder: PathBuf,
    editing: EditorFiles,
    order: Order,
}

impl PostStore {
    pub fn new(paths: &Paths) -> Self {
        Self {
            folder: paths.data_dir.join("comments"),
            editing: EditorFiles::of_posts(paths),
            order: Order::default(),
        }
    }

    pub fn editing(&self) -> &EditorFiles {
        &self.editing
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
        self.editing.clear()?;
        match fs::remove_dir_all(&self.folder) {
            Err(error) if error.kind() != ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }

    /// Writes a new file and gives it the name of the old one, so a crash leaves
    /// one of the two.
    pub fn save(&self, post: &PostDraft) -> Result<(), String> {
        let record = Record {
            version: VERSION,
            post: post.clone(),
        };
        let bytes = serde_json::to_vec_pretty(&record).map_err(|error| error.to_string())?;
        self.order.next(post.id, || {
            self.write(post.id, &bytes).map_err(|error| {
                format!(
                    "Could not save this on this computer: {}. Check the disk space.",
                    error.kind()
                )
            })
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
        fs::File::open(&self.folder)?.sync_all()
    }

    pub fn remove(&self, id: Uuid) -> Result<(), String> {
        self.order.next(id, || {
            remove(&self.path(id)).map_err(|error| {
                format!(
                    "Could not remove this from this computer: {}.",
                    error.kind()
                )
            })
        })
    }

    /// All of them, the oldest first, and why others can't be read.
    pub fn all(&self) -> (Vec<PostDraft>, Vec<String>) {
        let (mut posts, mut problems) = (Vec::new(), Vec::new());
        let entries = match fs::read_dir(&self.folder) {
            Ok(entries) => entries,
            Err(error) if error.kind() == ErrorKind::NotFound => return (posts, problems),
            Err(error) => {
                let why = error.kind();
                problems.push(format!("cruisectl can't read your unsent comments: {why}."));
                return (posts, problems);
            }
        };
        for path in entries.flatten().map(|entry| entry.path()) {
            if path.extension() != Some("json".as_ref()) {
                continue;
            }
            match read(&path) {
                Ok(post) => posts.push(post),
                Err(why) => problems.push(format!(
                    "cruisectl can't read an unsent comment. {why} It's in {}.",
                    path.display()
                )),
            }
        }
        posts.sort_by_key(|post| post.since);
        (posts, problems)
    }

    fn path(&self, id: Uuid) -> PathBuf {
        self.folder.join(format!("{id}.json"))
    }
}

fn read(path: &Path) -> Result<PostDraft, String> {
    let bytes = fs::read(path).map_err(|error| format!("{}.", error.kind()))?;
    // The text of the error can quote the comment.
    let damaged = |_| "It is damaged.".to_string();
    let version: Version = serde_json::from_slice(&bytes).map_err(damaged)?;
    if version.version > VERSION {
        return Err("It was made by a newer cruisectl. Please update.".into());
    }
    let record: Record = serde_json::from_slice(&bytes).map_err(damaged)?;
    let name = path.file_stem().and_then(|stem| stem.to_str());
    if name != Some(&record.post.id.to_string()) {
        return Err("Its name doesn't fit.".into());
    }
    Ok(record.post)
}

fn remove(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

#[cfg(test)]
#[path = "posts_tests.rs"]
mod tests;
