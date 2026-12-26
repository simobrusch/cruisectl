//! The work folder of a story while an agent works in it in a terminal, with the user
//! beside it.

use std::path::{Path, PathBuf};

use async_trait::async_trait;

use super::beside::Beside;
use super::failure::without_work;
use super::{GitFolders, failed, is_folder_quiet, main_of, question, sha, tools_of};
use crate::agent::AgentPlace;
use crate::clean::clean;
use crate::domain::Sha;
use crate::domain::work::WorkPlace;
use crate::engine::works::{Failure, Folders};
use crate::git::{AgentGit, Created, GitError, Imported, Trashed, WorkFolder, WorkFolders};

/// Names in a text for the user.
const MOST_NAMES: usize = 3;

/// How the user gets the commits of an agent. Its files are in the folder already, so Git
/// of the user would refuse to merge over them.
pub(super) const MERGE: &str = "Its files lie in the folder already, and all that is there gets \
     committed. So look there with \"git status\" first, and move away what doesn't belong in the \
     repo, such as a file with a password. Then run: \"git add --all\", \"git commit -m agent\", \
     \"git merge refs/agent/head\".";

/// Where an agent begins.
#[derive(Clone, Debug, PartialEq)]
pub struct Opening {
    pub place: AgentPlace,
    /// The newest commit of the branch.
    pub commit: Sha,
    /// What the user should know about the folder.
    pub notes: Vec<String>,
}

/// How a work folder looks while its agent works.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Look {
    /// `None` if another branch or commit is checked out.
    pub commit: Option<Sha>,
    /// What the user should know about it now.
    pub remarks: Vec<String>,
}

/// The work folders, for agents in terminals.
#[async_trait]
pub trait LiveFolders: Send + Sync {
    /// The branch of the work folder at this path, if it is one of the repo.
    async fn branch_at(&self, repo: &str, path: &Path) -> Result<Option<String>, Failure>;

    /// Goes on in the work folder of the branch, or makes one. Nobody but the user may be
    /// at work in there.
    async fn open(&self, work: &WorkPlace) -> Result<Opening, Failure>;

    /// Keeps the user's Git away from what the agent may have put there, and looks what is
    /// checked out. To be called every few seconds.
    async fn look(&self, work: &WorkPlace) -> Result<Look, Failure>;

    /// Takes over the commits of an agent that has ended. Says what became of them.
    async fn take_over(&self, work: &WorkPlace) -> Result<Option<String>, Failure>;

    /// Deletes the temporary folder of an agent that has ended or didn't start.
    async fn leave(&self, place: &AgentPlace);
}

#[async_trait]
impl LiveFolders for GitFolders {
    async fn branch_at(&self, repo: &str, path: &Path) -> Result<Option<String>, Failure> {
        let folders = self.linked.folders(repo).await?;
        let all = folders.list().await.map_err(failed)?;
        let found = all.iter().find(|folder| folder.path() == path);
        Ok(found.map(|folder| folder.branch().into()))
    }

    async fn open(&self, work: &WorkPlace) -> Result<Opening, Failure> {
        // Before anything is made for it.
        let (_, repo) = self.linked.settings_of(&work.repo).await?;
        let tools = tools_of(&repo).await?;
        let folders = self.linked.folders(&work.repo).await?;
        let found = folders.find(&work.branch).await.map_err(failed)?;
        let (folders, folder, news) = if let Some(folder) = found {
            (folders, folder, None)
        } else {
            self.make_or_adopt(work).await?
        };
        if !is_folder_quiet(&folder).await? {
            return Err(Failure {
                why: format!(
                    "A program from earlier still runs in the work folder {}",
                    folder.path().display()
                ),
                again: true,
            });
        }
        let git = match folders.prepare_agent(&folder).await {
            Ok(git) => git,
            Err(error) => return Err(self.refused(work, &folders, &folder, error).await),
        };
        let lacks = folders.look_again(&folder).await.map_err(failed)?;
        let left = left_behind(&folders, &folder, &git).await;
        let notes = news.into_iter().chain(missing_in(&lacks));
        let notes = notes.chain(left).collect();
        let commit = folders.checked_out(&folder).await.map_err(failed)?;
        let commit = commit.ok_or_else(|| question("Another branch was just checked out here"))?;
        let temp = self.temps.create().await?;
        Ok(Opening {
            place: AgentPlace {
                network: repo.network,
                tools,
                ..AgentPlace::new(&git, temp)
            },
            commit: sha(&commit),
            notes,
        })
    }

    async fn look(&self, work: &WorkPlace) -> Result<Look, Failure> {
        let (folders, folder) = GitFolders::open(self, work).await?;
        let guarded = folders.guard(&folder).await.map_err(failed)?;
        let commit = folders.checked_out(&folder).await.map_err(failed)?;
        let mut remarks = Vec::new();
        let repos: Vec<PathBuf> = guarded
            .repos
            .iter()
            .map(|repo| repo_at(&repo.path))
            .collect();
        if !repos.is_empty() {
            remarks.push(format!(
                "There are other Git repos in its folder: {}. Don't use Git inside of them: it \
                 could run what the agent has written there.",
                names(folder.path(), &repos)
            ));
        }
        if !guarded.unseen.is_empty() {
            remarks.push(format!(
                "Nobody could look into {}, so there may be other Git repos in there.",
                names(folder.path(), &guarded.unseen)
            ));
        }
        Ok(Look {
            commit: commit.as_ref().map(sha),
            remarks,
        })
    }

    async fn take_over(&self, work: &WorkPlace) -> Result<Option<String>, Failure> {
        let (folders, folder) = GitFolders::open(self, work).await?;
        if !is_folder_quiet(&folder).await? {
            return Err(Failure {
                why: "One of its programs still runs".into(),
                again: true,
            });
        }
        let imported = folders.import(&folder).await.map_err(failed)?;
        Ok(match imported {
            Imported::Nothing => None,
            Imported::Commits { .. } => {
                Some(format!("Its commits are on the branch {}.", work.branch))
            }
            Imported::Diverged { .. } => Some(format!(
                "You and the agent both made commits, so its own are not on the branch {} yet. \
                 {MERGE}",
                work.branch
            )),
            Imported::NeedsYou { submodules } => Some(format!(
                "Its commits change other repos inside of this one ({}), so they are not on the \
                 branch {} yet. Look at them first. {MERGE}",
                names(folder.path(), &submodules),
                work.branch
            )),
        })
    }

    async fn leave(&self, place: &AgentPlace) {
        self.leave_place(place).await;
    }
}

impl GitFolders {
    /// The work folder of a branch that has none yet.
    async fn make_or_adopt(
        &self,
        work: &WorkPlace,
    ) -> Result<(WorkFolders, WorkFolder, Option<String>), Failure> {
        let folders = self.linked.newest(&work.repo).await?;
        let is_known = folders.store().tip(&work.branch).await.map_err(failed)?;
        let news = is_known.is_some().then(|| {
            format!(
                "The branch {} was on GitHub already, so the agent goes on with it.",
                work.branch
            )
        });
        let created = if news.is_some() {
            folders.adopt(&work.branch).await
        } else {
            let main = main_of(&folders).await?;
            folders.create(&work.branch, &main).await
        };
        let created = created.map_err(failed)?;
        Ok((folders, created.folder, news))
    }

    /// Why no agent may start in a folder, with a step that helps.
    async fn refused(
        &self,
        work: &WorkPlace,
        folders: &WorkFolders,
        folder: &WorkFolder,
        error: GitError,
    ) -> Failure {
        let (place, branch) = (folder.path().display(), folder.branch());
        let own = folders.agent_folder(folder);
        let own = own.display();
        match error {
            GitError::OtherHead => question(format!(
                "Another branch or commit is checked out in the work folder {place}. Run \"git \
                 switch {branch}\" there, then start the agent again"
            )),
            // It also gives the user a name for these commits.
            GitError::AgentWork => match LiveFolders::take_over(self, work).await {
                Ok(Some(what)) => question(format!(
                    "The agent before has left commits. {what} The folder for that is {place}. If \
                     you have removed these commits on purpose, move {own} away instead. Then \
                     start the agent again"
                )),
                Ok(None) => question(format!(
                    "The agent before has left something in its own Git folder that isn't on the \
                     branch {branch}. Start the agent again after you have moved {own} away. What \
                     is in there stays there"
                )),
                Err(failure) => failure,
            },
            error => failed(error),
        }
    }
}

/// Runs on the thread of the work folders.
#[async_trait]
impl LiveFolders for Beside<GitFolders> {
    async fn branch_at(&self, repo: &str, path: &Path) -> Result<Option<String>, Failure> {
        let (repo, path) = (repo.to_string(), path.to_path_buf());
        self.run(|inner| async move { inner.branch_at(&repo, &path).await })
            .await
            .map_err(without_work)
    }

    async fn open(&self, work: &WorkPlace) -> Result<Opening, Failure> {
        let work = work.clone();
        self.run(|inner| async move { LiveFolders::open(&*inner, &work).await })
            .await
            .map_err(without_work)
    }

    async fn look(&self, work: &WorkPlace) -> Result<Look, Failure> {
        let work = work.clone();
        self.run(|inner| async move { inner.look(&work).await })
            .await
            .map_err(without_work)
    }

    async fn take_over(&self, work: &WorkPlace) -> Result<Option<String>, Failure> {
        let work = work.clone();
        self.run(|inner| async move { inner.take_over(&work).await })
            .await
            .map_err(without_work)
    }

    async fn leave(&self, place: &AgentPlace) {
        self.leave_place(place).await;
    }
}

/// What a work folder lacks for an agent. The user may have loaded files since.
fn missing_in(found: &Created) -> Vec<String> {
    let filters = found.has_filters.then(|| {
        "Some files belong to a filter such as Git LFS. cruisectl doesn't load them, so they may \
         be there only as the repo stores them."
            .into()
    });
    let submodules = (!found.submodules.is_empty()).then(|| {
        format!(
            "Other repos inside of this one are empty for the agent: {}.",
            names(found.folder.path(), &found.submodules)
        )
    });
    filters.into_iter().chain(submodules).collect()
}

/// What only the Git folder of the last agent has, which was just put aside.
async fn left_behind(folders: &WorkFolders, folder: &WorkFolder, git: &AgentGit) -> Option<String> {
    if git.left_behind.is_empty() {
        return None;
    }
    let old = folders.old_agents().await.ok();
    let is_here = |old: &&Trashed| old.branch == folder.branch();
    // The newest comes first.
    let old = old.as_ref().and_then(|old| old.iter().find(is_here));
    let place = old.map_or_else(String::new, |old| {
        format!(" cruisectl keeps them in {}.", old.path.display())
    });
    Some(format!(
        "The agent before has left commits or staged files that are not on the branch.{place}"
    ))
}

/// The folder with the files of a repo, which has its data in `.git`.
fn repo_at(data: &Path) -> PathBuf {
    let of_files = data.parent().filter(|_| data.ends_with(".git"));
    of_files.unwrap_or(data).into()
}

/// An agent chooses these names. Those in the folder are short.
fn names(folder: &Path, paths: &[PathBuf]) -> String {
    let short = |path: &PathBuf| {
        let path = path.strip_prefix(folder).unwrap_or(path);
        clean(&path.to_string_lossy())
    };
    let mut all: Vec<String> = paths.iter().take(MOST_NAMES).map(short).collect();
    if paths.len() > MOST_NAMES {
        all.push(format!("{} more", paths.len() - MOST_NAMES));
    }
    all.join(", ")
}
