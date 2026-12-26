//! The work folders of a repo and where they are.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use super::branch::check_branch;
use super::deadline::Deadline;
use super::error::{GitError, Taken};
use super::files::{on_disk, private_folder, read_small, rename};
use super::import::in_trash;
use super::lock::Lock;
use super::nested::guard;
use super::repo::Repo;
use super::stand_in::StandIn;
use super::store::Store;
use super::switch::{JOURNAL, recover};
use super::walk::Place;
use crate::files::replace;

const PATIENCE: Duration = Duration::from_secs(5);
/// Takes the place of `/`. No branch can have it in its name.
const SLASH: &str = "~";
/// Folders in the trash have a date before this.
const LONGEST_NAME: usize = 200;
/// Before the end of a name that was cut. No branch has two `/` in a row.
const CUT: &str = "~~";

/// The clone for one story. It stays the one for this branch, even if someone
/// checks out another one in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkFolder {
    pub(super) branch: String,
    pub(super) path: PathBuf,
}

impl WorkFolder {
    pub fn branch(&self) -> &str {
        &self.branch
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Its Git folder, which no agent sees.
    pub(super) fn data(&self) -> PathBuf {
        self.path.join(".git")
    }
}

/// Creates, finds and removes the work folders of one repo.
#[derive(Clone, Debug)]
pub struct WorkFolders {
    pub(super) store: Store,
}

impl WorkFolders {
    pub fn new(store: Store) -> Self {
        Self { store }
    }

    pub fn store(&self) -> &Store {
        &self.store
    }

    /// The folder that every clone reads its older commits from.
    pub(super) fn objects(&self) -> PathBuf {
        self.store.objects()
    }

    /// All work folders that are there. One that was moved or deleted by hand
    /// is not. An import that was cut off in one of them is ended.
    pub async fn list(&self) -> Result<Vec<WorkFolder>, GitError> {
        let (root, names) = (self.place("work"), self.names());
        let found = on_disk(move || {
            let entries = fs::read_dir(&root).into_iter().flatten().flatten();
            let found = entries.filter_map(|entry| {
                let branch = branch_in(&names, entry.file_name().to_str()?)?;
                let path = entry.path();
                check(&path).ok()?;
                Some(WorkFolder { branch, path })
            });
            let mut found: Vec<WorkFolder> = found.collect();
            found.sort_by(|a, b| a.branch.cmp(&b.branch));
            Ok(found)
        });
        let found = found.await?;
        for folder in &found {
            // The next action in it says what is wrong.
            if let Err(error) = self.finish_import(folder).await {
                tracing::warn!("an import is still not finished: {error}");
            }
        }
        Ok(found)
    }

    /// Where the work folder of a branch is or would be.
    pub(super) fn folder_of(&self, branch: &str) -> WorkFolder {
        WorkFolder {
            branch: branch.to_string(),
            path: self.place("work").join(name_of(branch)),
        }
    }

    /// The Git folder of the last agent there, if there is one. The user may move it away to
    /// begin without it, as [`WorkFolders::put_agent_aside`] does it.
    pub fn agent_folder(&self, folder: &WorkFolder) -> PathBuf {
        self.agent_of(&folder.branch)
    }

    /// Where the Git folder of the agent for this branch is, if there is one.
    pub(super) fn agent_of(&self, branch: &str) -> PathBuf {
        self.place("agents").join(name_of(branch))
    }

    /// Checks and locks a work folder, ends what was cut off in it, and keeps
    /// Git out of other repos in it.
    pub(super) async fn enter(&self, folder: &WorkFolder) -> Result<Arc<Lock>, GitError> {
        let lock = self.lock(&folder.branch).await?;
        self.look_after(folder).await?;
        Ok(lock)
    }

    /// The part of [`WorkFolders::enter`] after the lock.
    pub(super) async fn look_after(&self, folder: &WorkFolder) -> Result<(), GitError> {
        self.check(folder).await?;
        let (put_away, git) = (in_trash(&folder.path), self.agent_of(&folder.branch));
        if put_away.exists() && !git.exists() {
            rename(&put_away, &git).await?;
        }
        self.leave_unattended(folder).await?;
        let own = StandIn::of_folder(&self.store, &folder.path).await?;
        recover(&own, folder).await?;
        guard(folder, &own, false).await?;
        Ok(())
    }

    /// For the steps of an action that starts now.
    pub(super) fn deadline(&self, folder: &WorkFolder) -> Deadline {
        Deadline::new(folder, self.store.git.times.story)
    }

    /// The part of the data folder for this repo.
    pub(super) fn place(&self, kind: &str) -> PathBuf {
        self.store
            .data
            .join(kind)
            .join(self.store.repo().name.as_str())
    }

    /// Held for everything that changes the work folder of a branch.
    pub(super) async fn lock(&self, branch: &str) -> Result<Arc<Lock>, GitError> {
        Lock::wait(self.lock_file(branch)?, PATIENCE).await
    }

    pub(super) fn lock_file(&self, branch: &str) -> Result<PathBuf, GitError> {
        let folder = private_folder(&self.place("git/locks"))?;
        let name = name_of(branch);
        if name.contains(CUT) {
            self.note_name(&name, branch)?;
        }
        Ok(folder.join(name))
    }

    /// Two long branches could even have the same name for a folder.
    fn note_name(&self, name: &str, branch: &str) -> Result<(), GitError> {
        let file = private_folder(&self.names())?.join(name);
        match read_small(&file)? {
            Some(known) if known == branch.as_bytes() => Ok(()),
            Some(_) => Err(Taken::Path(self.folder_of(branch).path).into()),
            None => replace(&file, branch).map_err(|error| GitError::file(&file, &error)),
        }
    }

    pub(super) fn names(&self) -> PathBuf {
        self.place("git/names")
    }

    /// Ends an import that was cut off, if there is one.
    pub(super) async fn finish_import(&self, folder: &WorkFolder) -> Result<(), GitError> {
        if folder.data().join(JOURNAL).exists() {
            self.enter(folder).await?;
        }
        Ok(())
    }

    /// Fails if it isn't there, isn't one of this repo or no clone any more.
    pub(super) async fn check(&self, folder: &WorkFolder) -> Result<(), GitError> {
        if *folder != self.folder_of(&folder.branch) {
            return Err(GitError::Changed(folder.path.clone()));
        }
        let path = folder.path.clone();
        on_disk(move || check(&path)).await
    }
}

/// The name of a branch as the name of a folder.
pub(super) fn name_of(branch: &str) -> String {
    let name = branch.replace('/', SLASH);
    if name.len() <= LONGEST_NAME {
        return name;
    }
    let end = format!("{CUT}{:016x}", hash(branch));
    let mut length = LONGEST_NAME - end.len();
    while !name.is_char_boundary(length) {
        length -= 1;
    }
    name[..length].to_string() + &end
}

/// FNV-1a, which is the same in every version of the program.
fn hash(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// `names` is the folder where the full names of cut ones are.
pub(super) fn branch_in(names: &Path, name: &str) -> Option<String> {
    let branch = if name.contains(CUT) {
        String::from_utf8(read_small(&names.join(name)).ok()??).ok()?
    } else {
        name.replace(SLASH, "/")
    };
    let is_right = check_branch(&branch).is_ok() && name_of(&branch) == name;
    is_right.then_some(branch)
}

/// Whether this branch belongs to everyone, so that no story may use it.
pub(super) fn is_shared(repo: &Repo, branch: &str) -> bool {
    let shared = ["main", "master", repo.default_branch.as_str()];
    shared.iter().any(|name| name.eq_ignore_ascii_case(branch))
}

fn check(path: &Path) -> Result<(), GitError> {
    if fs::symlink_metadata(path).is_err() {
        return Err(GitError::Missing(path.to_path_buf()));
    }
    let data = Place::open(path).and_then(|place| place.below(Path::new(".git")));
    // Someone could have changed how branches are stored. We would see none.
    let is_ours = data.is_ok_and(|data| !data.has(Path::new("reftable")));
    if is_ours {
        return Ok(());
    }
    Err(GitError::Changed(path.to_path_buf()))
}
