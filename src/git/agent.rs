//! The Git folder that an agent gets in place of the one of the user.
//!
//! In the sandbox it is mounted over `.git` of the work folder, so the agent
//! can change all of it, also settings and hooks. Out here nobody uses it but
//! `import`, and that only in a sandbox.

use std::fmt::Write;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use jiff::Timestamp;

use super::call::{Call, Settings};
use super::deadline::Deadline;
use super::error::GitError;
use super::files::{is_missing, on_disk, private_folder, read_small, rename};
use super::import::{Imported, WAITING, drop_ref};
use super::layout::{Layout, core, quoted};
use super::lost::lost_commits;
use super::program::failure;
use super::remove::{has_more, repos_of_agent};
use super::repo::{Commit, RepoSettings};
use super::scratch::Temp;
use super::staged::LeftBehind;
use super::stand_in::StandIn;
use super::state::{check_idle, on_branch, own_tip};
use super::submodules::index;
use super::transfer::{pack, unpack};
use super::walk::Place;
use super::work_folder::{WorkFolder, WorkFolders, name_of};
use crate::files::replace;
use crate::pty::{AgentHome, Limits, Network};

/// Lies in the work folder's Git folder as long as the agent there is one that nobody
/// watches. That one can't reach it.
const UNATTENDED: &str = "cruisectl-unattended";

/// What the sandbox of an agent has to show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentGit {
    /// The work folder, which the agent may change.
    pub folder: PathBuf,
    /// To be mounted at `.git` in the work folder. The agent may change it.
    pub git: PathBuf,
    /// What Git needs to read, at the same paths.
    pub reads: Vec<PathBuf>,
    /// The folders of submodules. The sandbox has to show an empty folder in
    /// the place of each, which the agent can't change: Git outside goes into
    /// them, and would obey the settings of a repo that is there. It also has to
    /// keep the agent from renaming a folder above, see [`Limits::Agent`].
    pub submodules: Vec<PathBuf>,
    /// Not for the sandbox: commits of the last agent that were on no branch
    /// any more, and what it had only staged. They are only in the last one
    /// of [`WorkFolders::old_agents`] now.
    pub left_behind: LeftBehind,
}

impl AgentGit {
    /// For the sandbox of an agent that may change the files. The home and the
    /// temporary folder are those of [`Limits::Agent`], and so is the network.
    pub fn limits(&self, home: Option<AgentHome>, temp: PathBuf, network: Network) -> Limits {
        Limits::Agent {
            folder: self.folder.clone(),
            git: self.git.clone(),
            may_write: true,
            covered: self.submodules.clone(),
            reads: self.reads.clone(),
            home: home.map(Box::new),
            temp,
            network,
        }
    }
}

impl WorkFolders {
    /// Makes a new Git folder for the next agent: with the branch, the index
    /// and the name of the user from the work folder, and nothing else.
    ///
    /// Commits of the last agent are imported first. If that needs the user, or
    /// if there is more than the branch, it is [`GitError::AgentWork`]: see
    /// [`WorkFolders::import`] and [`WorkFolders::put_agent_aside`]. No agent
    /// may still be running here.
    pub async fn prepare_agent(&self, folder: &WorkFolder) -> Result<AgentGit, GitError> {
        self.prepare(folder, false).await
    }

    /// The same for an agent that nobody watches. It may only change files: its commits
    /// are never taken over, so their messages reach nobody. They stay in one of
    /// [`WorkFolders::old_agents`].
    pub async fn prepare_unattended(&self, folder: &WorkFolder) -> Result<AgentGit, GitError> {
        self.prepare(folder, true).await
    }

    async fn prepare(
        &self,
        folder: &WorkFolder,
        is_unattended: bool,
    ) -> Result<AgentGit, GitError> {
        if !self.store.git.has_sandbox() {
            return Err(GitError::NoSandbox);
        }
        let _lock = self.enter(folder).await?;
        check_idle(&folder.data()).await?;
        let deadline = Deadline::new(folder, self.store.git.times.story);
        let imported = self.import_locked(folder, &[], &deadline).await?;
        if !matches!(imported, Imported::Nothing | Imported::Commits { .. }) {
            return Err(GitError::AgentWork);
        }
        let own = StandIn::of_folder(&self.store, &folder.path).await?;
        if !on_branch(&own, &folder.branch).await? {
            return Err(GitError::OtherHead);
        }
        let git = self.agent_of(&folder.branch);
        let left_behind = if git.exists() {
            self.check_leftovers(folder, &own, &git).await?
        } else {
            LeftBehind::default()
        };
        let tip = own_tip(&own, &folder.branch).await?;
        let tip = tip.ok_or_else(|| GitError::NoCommit(format!("on {}", folder.branch)))?;
        let submodules = covers(folder, index(&own).await?.submodules).await?;
        let new = self.build_agent(folder, &own, &tip).await?;
        drop_ref(&own, WAITING).await?;
        self.set_aside(&folder.branch).await?;
        // Now, while there is none that it could be about.
        mark_unattended(&folder.data(), is_unattended).await?;
        rename(&new.path, &git).await?;
        Ok(AgentGit {
            folder: folder.path.clone(),
            git,
            reads: vec![self.objects()],
            submodules,
            left_behind,
        })
    }

    /// Takes the Git folder of the last agent away without importing it, after
    /// the user said so. It is one of [`WorkFolders::old_agents`] then, and is
    /// deleted after two weeks if it has nothing of its own. The files in
    /// the work folder stay as they are, and it may even be gone.
    pub async fn put_agent_aside(&self, branch: &str) -> Result<(), GitError> {
        self.check_name(branch)?;
        let folder = self.folder_of(branch);
        let _lock = match self.enter(&folder).await {
            Err(GitError::Missing(_)) => self.lock(branch).await?,
            lock => {
                let lock = lock?;
                let own = StandIn::of_folder(&self.store, &folder.path).await?;
                drop_ref(&own, WAITING).await?;
                lock
            }
        };
        self.set_aside(branch).await.map(drop)
    }

    /// Leaves the commits of an agent that nobody watched where nobody looks for new ones.
    /// If it can have a stash, that is an error this one time, or its work would be missing
    /// in the files without a word.
    pub(super) async fn leave_unattended(&self, folder: &WorkFolder) -> Result<(), GitError> {
        if !folder.data().join(UNATTENDED).exists() {
            return Ok(());
        }
        let git = self.agent_of(&folder.branch);
        let has_stash = on_disk(move || Ok(may_have_stash(&git))).await?;
        match self.set_aside(&folder.branch).await? {
            Some(old) if has_stash => {
                let folder = folder.path.clone();
                Err(GitError::Stash { folder, old })
            }
            _ => Ok(()),
        }
    }

    /// Also called for a branch whose work folder is gone. Returns where the folder is now.
    pub(super) async fn set_aside(&self, branch: &str) -> Result<Option<PathBuf>, GitError> {
        let git = self.agent_of(branch);
        if !git.exists() {
            return Ok(None);
        }
        let place = private_folder(&self.place("git/old"))?;
        let name = name_of(branch);
        let mut now = Timestamp::now().as_millisecond();
        let mut old = place.join(format!("{now}~{name}"));
        // Two can be put aside within a millisecond. The next free one keeps their order.
        while old.exists() {
            now += 1;
            old = place.join(format!("{now}~{name}"));
        }
        rename(&git, &old).await?;
        Ok(Some(old))
    }

    /// Fails if the last agent has begun something, or has submodules or commits
    /// that are neither on its branch nor at the remote. Returns what only its
    /// reflog or its index knows.
    async fn check_leftovers(
        &self,
        folder: &WorkFolder,
        own: &StandIn<'_>,
        git: &Path,
    ) -> Result<LeftBehind, GitError> {
        if check_idle(git).await.is_err() || !repos_of_agent(git).await?.is_empty() {
            return Err(GitError::AgentWork);
        }
        let theirs = StandIn::of_agent(&self.store, git).await?;
        let mut known = self.store.without_known().await?;
        let tip = own_tip(&theirs, &folder.branch).await?;
        if let Some(tip) = &tip {
            let _ = writeln!(known, "^{tip}");
        }
        known.push_str(&self.cloned_ones(&theirs).await?);
        if has_more(&theirs, &["--all"], &known).await? {
            return Err(GitError::AgentWork);
        }
        Ok(LeftBehind {
            commits: lost_commits(&theirs, &["--reflog"], &known, tip.as_ref()).await?,
            staged: self.only_staged(&theirs, Some(own)).await?,
        })
    }

    async fn build_agent(
        &self,
        folder: &WorkFolder,
        own: &StandIn<'_>,
        tip: &Commit,
    ) -> Result<Arc<Temp>, GitError> {
        let temp = Arc::new(self.store.scratch.folder()?);
        // Also files that are only in the index so far.
        let wanted = format!("{tip}\n{}", self.store.without_known().await?);
        let packed = pack(own, &wanted, Some("--indexed-objects")).await?;
        self.fill_repo(folder, &temp.path, tip, &packed, Some(&temp))
            .await?;
        self.copy_index(folder, own, &temp.path).await?;
        Ok(temp)
    }

    /// Makes a repo in this empty folder: with the branch at `tip`, and with the objects
    /// that are in the pack. `kept` stays as long as Git writes there.
    pub(super) async fn fill_repo(
        &self,
        folder: &WorkFolder,
        data: &Path,
        tip: &Commit,
        packed: &Path,
        kept: Option<&Arc<Temp>>,
    ) -> Result<(), GitError> {
        let refs = format!("{tip} refs/heads/{}\n", folder.branch);
        let layout = Layout {
            config: core(false, self.store.format) + &self.who_commits(folder).await?,
            head: &folder.branch,
            borrows_from: Some(&self.objects()),
            refs: refs.as_bytes(),
        };
        let written = layout.write(data);
        written.map_err(|error| GitError::file(data, &error))?;
        let call = |words: [&str; 4]| {
            let call = Call::new(Settings::Ours, words).with("GIT_DIR", data);
            kept.into_iter().fold(call, Call::keep)
        };
        let unpacked = self.store.git.ask(&unpack(call, packed)?).await;
        unpacked.map(drop)
    }

    /// In one piece, although the user may have split it.
    async fn copy_index(
        &self,
        folder: &WorkFolder,
        own: &StandIn<'_>,
        git: &Path,
    ) -> Result<(), GitError> {
        let (from, to) = (folder.data().join("index"), own.name("index"));
        let target = git.join("index");
        let copy = to.clone();
        on_disk(move || {
            let copied = fs::copy(&from, &copy).map(drop);
            copied.map_err(|error| GitError::file(&from, &error))
        })
        .await?;
        let call = own.call(["update-index", "--no-split-index"]);
        let answer = own.answer(&call.with("GIT_INDEX_FILE", &to)).await?;
        if answer.code != Some(0) {
            return Err(failure(&answer));
        }
        rename(&to, &target).await
    }

    /// The name and address for commits, as the user has set them for this
    /// work folder or in general.
    async fn who_commits(&self, folder: &WorkFolder) -> Result<String, GitError> {
        let here = RepoSettings::read(&self.store.git, &folder.data()).await?;
        let general = self.store.user_settings().await?;
        let mut text = "[user]\n".to_string();
        for name in ["name", "email"] {
            let key = format!("user.{name}");
            if let Some(value) = here.get(&key).or_else(|| general.get(&key)) {
                let value = value.replace(['\n', '\0'], " ");
                let _ = writeln!(text, "\t{name} = {}", quoted(&value));
            }
        }
        Ok(text)
    }
}

/// Whether an agent has put work into a stash, as far as its files tell without Git. What
/// can't be read could name one.
fn may_have_stash(git: &Path) -> bool {
    let is_there = match fs::symlink_metadata(git.join("refs/stash")) {
        Ok(_) => true,
        Err(error) => !is_missing(&error),
    };
    let names_it = |list: &[u8]| {
        let mut lines = list.split(|byte| *byte == b'\n');
        lines.any(|line| line.ends_with(b" refs/stash"))
    };
    let is_packed = match read_small(&git.join("packed-refs")) {
        Ok(list) => list.is_some_and(|list| names_it(&list)),
        Err(_) => true,
    };
    is_there || is_packed
}

/// Notes whose commits the next Git folder of an agent will have.
pub(super) async fn mark_unattended(data: &Path, is_unattended: bool) -> Result<(), GitError> {
    let mark = data.join(UNATTENDED);
    on_disk(move || {
        let done = if is_unattended {
            replace(&mark, "")
        } else {
            match fs::remove_file(&mark) {
                Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
                gone => gone,
            }
        };
        done.map_err(|error| GitError::file(&mark, &error))
    })
    .await
}

/// The full paths of these folders, with no link on the way: the sandbox would
/// cover another place.
async fn covers(folder: &WorkFolder, paths: Vec<PathBuf>) -> Result<Vec<PathBuf>, GitError> {
    let root = folder.path.clone();
    on_disk(move || {
        let place = Place::open(&root).map_err(|error| GitError::file(&root, &error))?;
        let is_link = |path: &&Path| place.entry(path).is_ok_and(|entry| entry.is_link);
        let on_the_way =
            |path: &PathBuf| path.ancestors().map(Path::to_path_buf).collect::<Vec<_>>();
        for path in paths.iter().flat_map(on_the_way) {
            if is_link(&path.as_path()) {
                return Err(GitError::Link(path));
            }
        }
        Ok(paths.iter().map(|path| root.join(path)).collect())
    })
    .await
}
