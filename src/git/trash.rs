//! Work folders that were removed. They stay for two weeks, and nothing in
//! them is packed or cleaned up in that time.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use jiff::Timestamp;

use super::error::{GitError, Taken};
use super::files::{on_disk, rename};
use super::import::{AGENT, in_trash};
use super::lock::Lock;
use super::repack::Most;
use super::walk::{Entry, Place, delete};
use super::work_folder::{WorkFolder, WorkFolders, branch_in, name_of};

/// The Git folder of a work folder.
const DATA: &str = ".git";
const TIME: Duration = Duration::from_secs(14 * 24 * 60 * 60);

/// A work folder in the trash, or an old Git folder of an agent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Trashed {
    pub branch: String,
    pub since: Timestamp,
    pub path: PathBuf,
}

impl Trashed {
    /// The name says everything, so that moving a folder is a single step.
    fn at(path: PathBuf, names: &Path) -> Option<Self> {
        let (since, branch) = path.file_name()?.to_str()?.split_once('~')?;
        Some(Self {
            branch: branch_in(names, branch)?,
            since: Timestamp::from_millisecond(since.parse().ok()?).ok()?,
            path,
        })
    }
}

impl WorkFolders {
    /// Everything in the trash, the newest first.
    pub async fn trash(&self) -> Result<Vec<Trashed>, GitError> {
        self.all_in("trash").await
    }

    pub(super) async fn all_in(&self, kind: &str) -> Result<Vec<Trashed>, GitError> {
        let (folder, names) = (self.place(kind), self.names());
        on_disk(move || {
            let entries = fs::read_dir(&folder).into_iter().flatten().flatten();
            let mut found: Vec<Trashed> = entries
                .filter_map(|entry| Trashed::at(entry.path(), &names))
                .collect();
            found.sort_by_key(|trashed| std::cmp::Reverse(trashed.since));
            Ok(found)
        })
        .await
    }

    /// Puts a work folder back to where it was.
    pub async fn restore(&self, trashed: &Trashed) -> Result<WorkFolder, GitError> {
        let _lock = self.lock(&trashed.branch).await?;
        if trashed.path.parent() != Some(&self.place("trash")) {
            return Err(GitError::Missing(trashed.path.clone()));
        }
        let folder = self.folder_of(&trashed.branch);
        match self.check(&folder).await {
            Err(GitError::Missing(_)) => {}
            Ok(()) => return Err(Taken::WorkFolder(folder).into()),
            Err(_) => return Err(Taken::Path(folder.path).into()),
        }
        self.set_aside(&trashed.branch).await?;
        rename(&trashed.path, &folder.path).await?;
        Ok(folder)
    }

    /// Deletes what has been in the trash for two weeks, and says how many
    /// work folders that were. One in which anything has changed since then stays.
    /// Also deletes the old Git folders of agents, but none with commits or staged
    /// files that the remote lacks.
    /// Meant for the start of the program: it packs the store anew if needed.
    pub async fn clean_up(&self, now: Timestamp) -> Result<usize, GitError> {
        if let Err(error) = self.store.repack(Most::default()).await {
            tracing::warn!("could not pack the store anew: {error}");
        }
        self.empty("git/old", now).await?;
        self.empty("trash", now).await
    }

    async fn empty(&self, kind: &str, now: Timestamp) -> Result<usize, GitError> {
        let mut count = 0;
        for trashed in self.all_in(kind).await? {
            let age = now.duration_since(trashed.since);
            if age.unsigned_abs() < TIME || age.is_negative() {
                continue;
            }
            // Someone could be about to restore it.
            let Some(_lock) = Lock::try_take(&self.lock_file(&trashed.branch)?)? else {
                continue;
            };
            let has_work = match kind {
                "git/old" => self.keeps_agent(&trashed).await,
                _ => has_new_work(&trashed).await,
            };
            if has_work {
                continue;
            }
            self.delete_soon(&trashed.path).await?;
            count += 1;
        }
        Ok(count)
    }

    /// Nobody can take half a folder for a whole one.
    pub(super) async fn delete_soon(&self, folder: &Path) -> Result<(), GitError> {
        let gone = self.store.scratch.name();
        rename(folder, &gone).await?;
        let deleted = on_disk(move || delete(&gone).map_err(|error| GitError::file(&gone, &error)));
        // The next start of the program tries again.
        if let Err(error) = deleted.await {
            tracing::warn!("could not delete all of a folder: {error}");
        }
        Ok(())
    }

    /// Work that nobody else has is never deleted because of its age.
    async fn keeps_agent(&self, old: &Trashed) -> bool {
        let has_work = self.has_agent_work(&old.path).await;
        has_work.unwrap_or_else(|error| {
            tracing::warn!("kept what an agent left behind: {error}");
            true
        })
    }

    /// Together with the Git folder of its agent, which goes first. If only
    /// that happened, `enter` takes it back.
    ///
    /// `since` is a time before somebody looked at what is in it. Whatever changes after
    /// that is new work, which nobody has seen.
    pub(super) async fn move_to_trash(
        &self,
        folder: &WorkFolder,
        since: Timestamp,
    ) -> Result<Trashed, GitError> {
        let since = since.as_millisecond();
        let name = format!("{since}~{}", name_of(&folder.branch));
        let trashed = Trashed::at(self.place("trash").join(name), &self.names());
        let trashed = trashed.ok_or_else(|| GitError::Changed(folder.path.clone()))?;
        let git = self.agent_of(&folder.branch);
        if git.exists() {
            rename(&git, &in_trash(&folder.path)).await?;
        }
        rename(&folder.path, &trashed.path).await?;
        Ok(trashed)
    }
}

/// Whether anything in it was changed after it was moved. A terminal or an editor can go
/// along, and then somebody works on there. What can't be read could be such work too.
async fn has_new_work(trashed: &Trashed) -> bool {
    let (path, since) = (trashed.path.clone(), trashed.since.as_millisecond());
    let has_new = on_disk(move || {
        let is_new = |entry: &Entry| {
            // These two change when the Git folder of the agent moves in.
            let is_ours = entry.is_folder && [DATA, AGENT].map(Path::new).contains(&&*entry.path);
            let changed = entry.changed.map(Timestamp::as_millisecond);
            !is_ours && changed.is_none_or(|changed| changed > since)
        };
        let place = Place::open(&path);
        let has_new = place.and_then(|place| place.has_any(&mut { is_new }));
        has_new.map_err(|error| GitError::file(&path, &error))
    });
    let path = trashed.path.display();
    match has_new.await {
        Ok(false) => false,
        Ok(true) => {
            tracing::warn!("kept {path}, since it was changed after it was moved there");
            true
        }
        Err(error) => {
            tracing::warn!("kept {path}: {error}");
            true
        }
    }
}
