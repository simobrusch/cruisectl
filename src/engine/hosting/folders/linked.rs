//! The repos of the settings, linked for the works.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use tokio::sync::OnceCell;

use super::failure::{failed, question};
use super::without_stop;
use crate::clean::clean;
use crate::config::{Config, RepoConfig};
use crate::engine::hosting::ReadSettings;
use crate::engine::hosting::settings::Reader;
use crate::engine::works::Failure;
use crate::git::{Git, GitError, Repo, RepoName, Store, WorkFolders};

pub(super) struct Linked {
    data_dir: PathBuf,
    settings: Reader,
    git: OnceCell<Git>,
    /// By the name that the work has for its repo.
    repos: Mutex<HashMap<String, WorkFolders>>,
}

impl Linked {
    pub fn new(data_dir: &Path, settings: ReadSettings) -> Self {
        Self {
            data_dir: data_dir.into(),
            settings: Reader::new(settings),
            git: OnceCell::new(),
            repos: Mutex::default(),
        }
    }

    #[cfg(test)]
    pub fn with_git(self, git: Git) -> Self {
        Self {
            git: OnceCell::new_with(Some(git)),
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
        let is_it = |of: &&RepoConfig| {
            let name = of.github.as_ref();
            name.is_some_and(|name| name.eq_ignore_ascii_case(repo))
        };
        let of = config.repos.iter().find(is_it).cloned();
        let of = of.ok_or_else(|| {
            let name = clean(repo);
            question(format!(
                "Your settings have no repo {name} any more. Add it again, or drop this work"
            ))
        })?;
        Ok((config, of))
    }

    /// The work folders of a repo, which is linked first if it isn't yet.
    pub async fn folders(&self, repo: &str) -> Result<WorkFolders, Failure> {
        let (git, path) = self.place(repo).await?;
        let address = git.address(&path).await.map_err(failed)?;
        let known = self.known(repo);
        let known = known.filter(|folders| {
            let known = folders.store().repo();
            known.path == path && Some(&known.address) == address.as_ref()
        });
        match known {
            Some(folders) => Ok(folders),
            None => self.link(git, repo, path).await,
        }
    }

    /// The same, with all that the remote has now.
    pub async fn newest(&self, repo: &str) -> Result<WorkFolders, Failure> {
        let (git, path) = self.place(repo).await?;
        let folders = self.link(git, repo, path).await?;
        folders.store().fetch().await.map_err(failed)?;
        Ok(folders)
    }

    async fn place(&self, repo: &str) -> Result<(&Git, PathBuf), Failure> {
        let (_, of) = self.settings_of(repo).await?;
        let git = self.git.get_or_try_init(Git::find).await.map_err(failed)?;
        Ok((git, of.path))
    }

    async fn link(&self, git: &Git, name: &str, path: PathBuf) -> Result<WorkFolders, Failure> {
        let short = RepoName::parse(name).map_err(failed)?;
        // Before anything is asked at that address.
        if let Some(address) = git.address(&path).await.map_err(failed)?
            && !address.is_of(name)
        {
            return Err(question(format!(
                "The repo in {} doesn't push to {name}. Its remote is {address}",
                path.display()
            )));
        }
        let repo = Repo::find(git, &self.data_dir, short, path);
        let repo = repo.await.map_err(failed)?;
        let known = self.known(name);
        if let Some(known) = known.filter(|known| *known.store().repo() == repo) {
            return Ok(known);
        }
        let store = match Store::open(git.clone(), &self.data_dir, &repo).await {
            Err(GitError::NotLinked(_)) => Store::link(git.clone(), &self.data_dir, &repo).await,
            store => store,
        };
        let folders = WorkFolders::new(store.map_err(failed)?);
        let mut repos = self.repos.lock().unwrap_or_else(PoisonError::into_inner);
        repos.insert(name.into(), folders.clone());
        Ok(folders)
    }

    fn known(&self, repo: &str) -> Option<WorkFolders> {
        let repos = self.repos.lock().unwrap_or_else(PoisonError::into_inner);
        repos.get(repo).cloned()
    }
}
