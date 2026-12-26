//! Creates work folders. What exists already is offered for use, never
//! replaced.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::branch::check_branch;
use super::call::{Call, Settings};
use super::error::{GitError, Taken};
use super::files::{on_disk, rename, stream};
use super::filters::{QUESTION, has_filter};
use super::layout::{Layout, core, quoted};
use super::repo::Commit;
use super::scratch::Temp;
use super::stand_in::StandIn;
use super::submodules::{hide, index};
use super::work_folder::{WorkFolder, WorkFolders, is_shared};

/// A work folder, and what is missing in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Created {
    pub folder: WorkFolder,
    /// Some files belong to a filter such as Git LFS. They are there as the
    /// repo stores them, and changes of them can't be pushed from here.
    pub has_filters: bool,
    /// Folders of other repos, which are empty.
    pub submodules: Vec<PathBuf>,
}

/// Keeps Git out of submodules, whatever `.gitmodules` and the user's general
/// settings say. The last one keeps the marks of submodules (see `submodules`)
/// with a sparse checkout.
const CLOSED: &str = "[submodule]\n\trecurse = false\n\
    [fetch]\n\trecurseSubmodules = false\n\
    [push]\n\trecurseSubmodules = no\n\
    [status]\n\tsubmoduleSummary = false\n\
    [diff]\n\tsubmodule = short\n\
    [sparse]\n\texpectFilesOutsideOfPatterns = true\n";

/// Names the commit that a clone started from.
pub(super) const START: &str = "refs/cruisectl/start";

impl WorkFolders {
    /// A new branch at `base`, which the store has to know. If the branch or
    /// the folder exists, it is [`GitError::Taken`] and
    /// [`WorkFolders::adopt`] uses what is there.
    pub async fn create(&self, branch: &str, base: &Commit) -> Result<Created, GitError> {
        self.check_name(branch)?;
        let _lock = self.lock(branch).await?;
        let folder = self.folder_of(branch);
        if self.is_there(&folder).await? {
            return Err(Taken::WorkFolder(folder).into());
        }
        if let Some(commit) = self.store.tip(branch).await? {
            return Err(Taken::Branch(commit).into());
        }
        if !self.store.contains(base).await? {
            return Err(GitError::NoCommit(base.to_string()));
        }
        self.build(folder, base).await
    }

    /// Uses the work folder of a branch, or creates one for a branch that the
    /// remote had at the last fetch.
    pub async fn adopt(&self, branch: &str) -> Result<Created, GitError> {
        self.check_name(branch)?;
        let folder = self.folder_of(branch);
        let _lock = match self.enter(&folder).await {
            Err(GitError::Missing(_)) => self.lock(branch).await?,
            Err(GitError::Changed(path)) => return Err(Taken::Path(path).into()),
            lock => lock?,
        };
        if self.is_there(&folder).await? {
            return self.describe(&folder.path.clone(), folder).await;
        }
        let tip = self.store.tip(branch).await?;
        let tip = tip.ok_or_else(|| GitError::NoCommit(format!("on the branch {branch}")))?;
        self.build(folder, &tip).await
    }

    pub(super) fn check_name(&self, branch: &str) -> Result<(), GitError> {
        check_branch(branch)?;
        if is_shared(self.store.repo(), branch) {
            return Err(GitError::Protected(branch.to_string()));
        }
        Ok(())
    }

    pub(super) async fn is_there(&self, folder: &WorkFolder) -> Result<bool, GitError> {
        match self.check(folder).await {
            Ok(()) => Ok(true),
            Err(GitError::Missing(_)) => Ok(false),
            Err(GitError::Changed(path)) => Err(Taken::Path(path).into()),
            Err(error) => Err(error),
        }
    }

    /// What is missing in a work folder that was made earlier. The files of a filter count
    /// even if the user has loaded them since.
    pub async fn look_again(&self, folder: &WorkFolder) -> Result<Created, GitError> {
        let _lock = self.enter(folder).await?;
        self.describe(&folder.path, folder.clone()).await
    }

    async fn build(&self, folder: WorkFolder, commit: &Commit) -> Result<Created, GitError> {
        // From a work folder that was moved or deleted by hand.
        let git = self.agent_of(&folder.branch);
        if git.exists() && self.has_agent_work(&git).await? {
            return Err(GitError::AgentWork);
        }
        let (temp, created) = self.write_folder(folder, commit).await?;
        self.put_in_place(&temp, &created).await?;
        Ok(created)
    }

    /// Everything happens under a temporary name, so a clone with the right
    /// name is always whole.
    pub(super) async fn write_folder(
        &self,
        folder: WorkFolder,
        commit: &Commit,
    ) -> Result<(Arc<Temp>, Created), GitError> {
        let temp = Arc::new(self.store.scratch.folder()?);
        self.write_clone(&temp.path.join(".git"), &folder.branch, commit)
            .await?;
        // No agent was here yet, and all settings are ours.
        let words = ["reset", "--hard", "--quiet", "--no-recurse-submodules"];
        let call = Call::new(Settings::Ours, words)
            .with("GIT_DIR", temp.path.join(".git"))
            .with("GIT_WORK_TREE", &temp.path)
            .keep(&temp);
        self.store.git.ask(&call.long()).await?;
        let created = self.describe(&temp.path, folder).await?;
        Ok((temp, created))
    }

    pub(super) async fn put_in_place(
        &self,
        temp: &Temp,
        created: &Created,
    ) -> Result<(), GitError> {
        self.set_aside(&created.folder.branch).await?;
        rename(&temp.path, &created.folder.path).await
    }

    async fn write_clone(
        &self,
        data: &Path,
        branch: &str,
        commit: &Commit,
    ) -> Result<(), GitError> {
        let known = self.store.refs().await?;
        let mut refs = as_remote(&known);
        refs.extend(format!("{commit} refs/heads/{branch}\n{commit} {START}\n").bytes());
        let address = quoted(&self.store.repo().address.without_login());
        let core = core(false, self.store.format);
        let config = format!(
            "{core}[remote \"origin\"]\n\turl = {address}\n\
             \tfetch = +refs/heads/*:refs/remotes/origin/*\n\
             [branch {}]\n\tremote = origin\n\tmerge = {}\n{CLOSED}",
            quoted(branch),
            quoted(&format!("refs/heads/{branch}")),
        );
        let (objects, data) = (self.store.objects(), data.to_path_buf());
        let branch = branch.to_string();
        on_disk(move || {
            let layout = Layout {
                config,
                head: &branch,
                borrows_from: Some(&objects),
                refs: &refs,
            };
            layout
                .write(&data)
                .map_err(|error| GitError::file(&data, &error))
        })
        .await
    }

    /// `path` is where the clone is right now.
    async fn describe(&self, path: &Path, folder: WorkFolder) -> Result<Created, GitError> {
        let stand_in = StandIn::of_folder(&self.store, path).await?;
        let index = index(&stand_in).await?;
        hide(&stand_in, &index, |call| call).await?;
        let submodules = index.submodules;
        let files = stand_in.call(["ls-files", "-z"]);
        let files = stand_in.ask_about_files(files).await?;
        let files = File::open(&files).map_err(|error| GitError::file(&files, &error))?;
        let question = stand_in.call(QUESTION).input(files);
        let answer = stand_in.ask_about_files(question).await?;
        Ok(Created {
            folder,
            has_filters: on_disk(move || has_filter(stream(&answer)?)).await?,
            submodules,
        })
    }
}

/// The branches of the store under the names that they have in a clone.
fn as_remote(refs: &[u8]) -> Vec<u8> {
    let renamed = |line: &[u8]| {
        let space = line.iter().position(|byte| *byte == b' ')?;
        let branch = line[space + 1..].strip_prefix(b"refs/heads/")?;
        Some([&line[..space], b" refs/remotes/origin/", branch].concat())
    };
    let lines = refs.split_inclusive(|byte| *byte == b'\n');
    lines
        .flat_map(|line| renamed(line).unwrap_or_else(|| line.to_vec()))
        .collect()
}
