//! The repos of the settings, linked for the works.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use jiff::Timestamp;
use tokio::time::timeout;

use super::failure::{OR_DROP, failed, question};
use super::without_stop;
use crate::clean::clean;
use crate::config::{Config, RepoConfig};
use crate::engine::create::{DISK_LIMIT, on_disk};
use crate::engine::hosting::ReadSettings;
use crate::engine::hosting::settings::Reader;
use crate::engine::text::SLOW_DISK;
use crate::engine::works::Failure;
use crate::git::{Address, Git, GitError, Repo, RepoName, Store, WorkFolders};

/// The place of all that was ever linked, in the data folder.
const STORES: &str = "git/stores";

pub(super) struct Linked {
    data_dir: PathBuf,
    settings: Reader,
    git: Mutex<Option<Git>>,
    /// By the name that the work has for its repo.
    repos: Mutex<HashMap<String, WorkFolders>>,
}

impl Linked {
    pub fn new(data_dir: &Path, settings: ReadSettings) -> Self {
        Self {
            data_dir: data_dir.into(),
            settings: Reader::new(settings),
            git: Mutex::default(),
            repos: Mutex::default(),
        }
    }

    #[cfg(test)]
    pub fn with_git(self, git: Git) -> Self {
        Self {
            git: Mutex::new(Some(git)),
            ..self
        }
    }

    /// What the user has set for a repo. Without it, nothing happens there any more.
    pub async fn settings_of(&self, repo: &str) -> Result<(Config, RepoConfig), Failure> {
        // There is a work, so there were settings.
        let config = self.settings.read(true).await;
        let (config, _) = config.map_err(|why| Failure {
            why: without_stop(&why),
            again: true,
        })?;
        let of = repo_in(&config, repo)?.clone();
        Ok((config, of))
    }

    /// The work folders of a repo, which is linked first if it isn't yet.
    pub async fn folders(&self, repo: &str) -> Result<WorkFolders, Failure> {
        let (git, path) = self.place(repo).await?;
        let address = address(&git, &path).await?;
        let known = self.known(repo, &git);
        let known = known.filter(|folders| {
            let known = folders.store().repo();
            known.path == path && Some(&known.address) == address.as_ref()
        });
        match known {
            Some(folders) => Ok(folders),
            None => self.link(&git, repo, path).await,
        }
    }

    /// The same, with all that the remote has now.
    pub async fn newest(&self, repo: &str) -> Result<WorkFolders, Failure> {
        let (git, path) = self.place(repo).await?;
        let folders = self.link(&git, repo, path).await?;
        folders.store().fetch().await.map_err(failed)?;
        Ok(folders)
    }

    async fn place(&self, repo: &str) -> Result<(Git, PathBuf), Failure> {
        let (_, of) = self.settings_of(repo).await?;
        Ok((self.git().await?, of.path))
    }

    /// Without a sandbox, it looks again each time: the user can have installed it since,
    /// or the computer was too busy.
    async fn git(&self) -> Result<Git, Failure> {
        let known = lock(&self.git).clone();
        let git = match known {
            Some(git) if git.has_sandbox() => return Ok(git),
            Some(git) => git.look_for_sandbox().await,
            None => Git::find().await,
        };
        let git = git.map_err(failed)?;
        *lock(&self.git) = Some(git.clone());
        Ok(git)
    }

    /// Cleans up in the repos of the settings that had works. It asks no remote.
    pub async fn clean_up(&self, now: Timestamp) {
        let stores = self.data_dir.join(STORES);
        if !on_disk(move || stores.exists()).await.unwrap_or(false) {
            return;
        }
        let config = match self.settings.read(false).await {
            Ok((config, _)) => config,
            Err(why) => {
                tracing::warn!("no old work folders were deleted: {why}");
                return;
            }
        };
        for repo in config.repos {
            let Some(name) = repo.github else {
                continue;
            };
            if let Err(failure) = self.clean_up_in(&name, repo.path, now).await {
                tracing::warn!("could not clean up in a repo: {}", failure.why);
            }
        }
    }

    async fn clean_up_in(&self, name: &str, path: PathBuf, now: Timestamp) -> Result<(), Failure> {
        let git = self.git().await?;
        let Some(folders) = self.opened(git, name, path).await? else {
            return Ok(());
        };
        folders.clean_up(now).await.map(drop).map_err(failed)
    }

    /// The work folders of a repo, if it was ever linked. It asks no remote.
    pub async fn existing(&self, repo: &str) -> Result<Option<WorkFolders>, Failure> {
        let (git, path) = self.place(repo).await?;
        self.opened(git, repo, path).await
    }

    async fn opened(
        &self,
        git: Git,
        name: &str,
        path: PathBuf,
    ) -> Result<Option<WorkFolders>, Failure> {
        let Some(address) = address(&git, &path).await? else {
            return Ok(None);
        };
        let repo = Repo {
            name: RepoName::parse(name).map_err(failed)?,
            path,
            address,
            // Nobody asks for it here.
            default_branch: "main".into(),
        };
        match Store::open(git, &self.data_dir, &repo).await {
            Err(GitError::NotLinked(_)) => Ok(None),
            store => Ok(Some(WorkFolders::new(store.map_err(failed)?))),
        }
    }

    pub async fn link(&self, git: &Git, name: &str, path: PathBuf) -> Result<WorkFolders, Failure> {
        let short = RepoName::parse(name).map_err(failed)?;
        // Before anything is asked at that address.
        if let Some(address) = address(git, &path).await?
            && !address.is_of(name)
        {
            return Err(question(format!(
                "The repo in {} doesn't push to {name}. Its remote is {address}",
                path.display()
            )));
        }
        let repo = Repo::find(git, &self.data_dir, short, path);
        let repo = repo.await.map_err(failed)?;
        let known = self.known(name, git);
        if let Some(known) = known.filter(|known| *known.store().repo() == repo) {
            return Ok(known);
        }
        let store = match Store::open(git.clone(), &self.data_dir, &repo).await {
            Err(GitError::NotLinked(_)) => Store::link(git.clone(), &self.data_dir, &repo).await,
            store => store,
        };
        let folders = WorkFolders::new(store.map_err(failed)?);
        lock(&self.repos).insert(name.into(), folders.clone());
        Ok(folders)
    }

    /// With a sandbox if there is one by now.
    fn known(&self, repo: &str, git: &Git) -> Option<WorkFolders> {
        let mut repos = lock(&self.repos);
        let known = repos.get_mut(repo)?;
        if git.has_sandbox() && !known.store().has_sandbox() {
            *known = WorkFolders::new(known.store().clone().with_git(git.clone()));
        }
        Some(known.clone())
    }
}

/// The user's repo can be on a disk that hangs.
async fn address(git: &Git, path: &Path) -> Result<Option<Address>, Failure> {
    let address = timeout(DISK_LIMIT, git.address(path)).await;
    let address = address.map_err(|_| Failure {
        why: without_stop(SLOW_DISK),
        again: true,
    })?;
    address.map_err(failed)
}

/// What the user has set for the repo of a work.
pub(in crate::engine::hosting) fn repo_in<'a>(
    config: &'a Config,
    repo: &str,
) -> Result<&'a RepoConfig, Failure> {
    let is_it = |of: &&RepoConfig| {
        let name = of.github.as_ref();
        name.is_some_and(|name| name.eq_ignore_ascii_case(repo))
    };
    let of = config.repos.iter().find(is_it);
    of.ok_or_else(|| not_there(config, repo))
}

/// A repo without its folder counts as missing in the settings, for example while its disk
/// isn't connected. Nobody should drop a work for that.
fn not_there(config: &Config, repo: &str) -> Failure {
    let name = clean(repo);
    let mut missing = config.missing_repos.iter();
    match missing.find(|missing| missing.github.eq_ignore_ascii_case(repo)) {
        Some(missing) => Failure {
            why: format!(
                "The folder {} of {name} is missing. Connect its disk, or correct the path in \
                 your settings",
                clean(&missing.folder)
            ),
            again: true,
        },
        None => question(format!(
            "Your settings have no repo {name} any more, or its folder is missing. Bring it \
             back{OR_DROP}"
        )),
    }
}

fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}
