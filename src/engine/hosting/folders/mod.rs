//! The work folders on Git, and what the steps of a work do in them.
//!
//! The steps come one after the other, and the engine sees to it that nobody else is
//! in the folder of a work. What the user has to decide first is an error that ends in
//! a question, and by then nothing has changed.

mod failure;
mod inspect;
mod linked;
mod quiet;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use tokio_util::sync::CancellationToken;

use self::failure::{failed, question};
use self::linked::Linked;
use super::ReadSettings;
use crate::agent::{AgentPlace, Runner, TestEnd, TestStop};
use crate::clean::clean;
use crate::domain::Sha;
use crate::domain::work::{Merged, Tree, WeakId, WorkPlace};
use crate::engine::create::on_disk;
use crate::engine::works::{Cut, Failure, Folders, Newest, Start};
use crate::git::{
    AgreedFiles, Commit, GitError, Head, MainMerged, Taken, WorkFolder, WorkFolders, delete_folder,
};
use crate::paths::create_private_dir;

/// Where the folders are that agents and tests get for their own files.
const TEMP: &str = "agent-temp";

pub(super) struct GitFolders {
    linked: Linked,
    runner: Arc<Runner>,
    temp: PathBuf,
}

impl GitFolders {
    /// Everything is kept in `data_dir`, and the runner has to be the one for all steps.
    pub fn new(data_dir: &Path, runner: Arc<Runner>, settings: ReadSettings) -> Self {
        Self {
            linked: Linked::new(data_dir, settings),
            runner,
            temp: data_dir.join(TEMP),
        }
    }

    /// With this Git in place of the one that is installed.
    #[cfg(test)]
    fn with_git(self, git: crate::git::Git) -> Self {
        Self {
            linked: self.linked.with_git(git),
            ..self
        }
    }

    /// The folder of a work that has one.
    async fn open(&self, work: &WorkPlace) -> Result<(WorkFolders, WorkFolder), Failure> {
        let folders = self.linked.folders(&work.repo).await?;
        let folder = folder_of(&folders, work).await?;
        Ok((folders, folder))
    }

    async fn empty_temp(&self, work: &WorkPlace) -> Result<PathBuf, Failure> {
        let folder = self.temp.join(work.id.0.to_string());
        let made = on_disk(move || {
            if folder.symlink_metadata().is_ok() {
                delete_folder(&folder)?;
            }
            create_private_dir(&folder)?;
            folder.canonicalize()
        });
        let made = made.await.map_err(|why| Failure { why, again: true })?;
        made.map_err(|error| Failure {
            why: format!("The folder for temporary files can't be used: {error}"),
            again: true,
        })
    }
}

#[async_trait]
impl Folders for GitFolders {
    async fn make(&self, work: &WorkPlace) -> Result<Start, Failure> {
        let folders = self.linked.newest(&work.repo).await?;
        let main = main_of(&folders).await?;
        match folders.create(&work.branch, &main).await {
            Ok(created) => {
                let newest = folders.newest(&created.folder).await.map_err(failed)?;
                Ok(start(&newest))
            }
            Err(GitError::Taken(Taken::WorkFolder(folder))) => {
                // Commits of an agent that nobody has taken over yet are changes too.
                folders.import(&folder).await.map_err(failed)?;
                let start = untouched(&folders, &folder).await?;
                start.ok_or_else(|| {
                    question(format!(
                        "There are changes from earlier in the work folder {}. Move it elsewhere, \
                         then go on",
                        folder.path().display()
                    ))
                })
            }
            Err(error) => Err(failed(error)),
        }
    }

    async fn find(&self, work: &WorkPlace) -> Result<Option<Start>, Failure> {
        let folders = self.linked.folders(&work.repo).await?;
        match folders.find(&work.branch).await.map_err(failed)? {
            // One with changes isn't the one that was just made.
            Some(folder) => untouched(&folders, &folder).await,
            None => Ok(None),
        }
    }

    async fn is_quiet(&self, work: &WorkPlace) -> Result<bool, Failure> {
        let folders = self.linked.folders(&work.repo).await?;
        let Some(folder) = folders.find(&work.branch).await.map_err(failed)? else {
            return Ok(true);
        };
        let looked = on_disk(move || quiet::is_quiet(folder.path())).await;
        let looked = looked.map_err(|why| Failure { why, again: true })?;
        looked.map_err(|error| Failure {
            why: format!("The programs that run here can't be listed: {error}"),
            again: true,
        })
    }

    async fn tree(&self, work: &WorkPlace) -> Result<Tree, Failure> {
        let (folders, folder) = self.open(work).await?;
        let tree = folders.tree(&folder).await.map_err(failed)?;
        Ok(tree_of(&tree))
    }

    async fn agent_place(&self, work: &WorkPlace) -> Result<AgentPlace, Failure> {
        let (folders, folder) = self.open(work).await?;
        let (_, repo) = self.linked.settings_of(&work.repo).await?;
        let git = folders.prepare_agent(&folder).await.map_err(failed)?;
        let temp = self.empty_temp(work).await?;
        Ok(AgentPlace {
            network: repo.network,
            ..AgentPlace::new(&git, temp)
        })
    }

    async fn test(&self, work: &WorkPlace, stop: CancellationToken) -> Result<Cut<bool>, Failure> {
        let (config, repo) = self.linked.settings_of(&work.repo).await?;
        let Some(command) = repo.test else {
            return Ok(Cut::Done(true));
        };
        let place = self.agent_place(work).await?;
        let limit = Duration::from_secs(u64::from(config.of_loop.minutes) * 60);
        let run = self.runner.run_test(&place, &command, limit, stop).await;
        let TestEnd { how, code, .. } = run.map_err(|why| Failure {
            why: without_stop(&why),
            again: true,
        })?;
        match how {
            TestStop::Stopped => Ok(Cut::Stopped),
            TestStop::DiskFull => Err(Failure {
                why: "The disk is nearly full, so the tests were stopped".into(),
                again: true,
            }),
            // An agent can have written a loop without an end, and can repair it.
            TestStop::Ended | TestStop::TimeUp => Ok(Cut::Done(code == Some(0))),
        }
    }

    async fn newest(&self, work: &WorkPlace) -> Result<Newest, Failure> {
        let (folders, folder) = self.open(work).await?;
        let newest = folders.newest(&folder).await.map_err(failed)?;
        Ok(Newest {
            commit: sha(&newest.commit),
            parents: newest.parents.iter().map(sha).collect(),
            tree: tree_of(&newest.tree),
        })
    }

    async fn commit(
        &self,
        work: &WorkPlace,
        since: &Sha,
        files: &Tree,
        message: &str,
    ) -> Result<Option<Sha>, Failure> {
        let (folders, folder) = self.open(work).await?;
        let since = commit_of(since)?;
        let tested = crate::git::Tree::parse(&files.0);
        let agreed = AgreedFiles {
            tested: Some(tested.ok_or_else(|| question("Nobody knows which files were tested"))?),
            ..AgreedFiles::default()
        };
        let half = folders.half_merge(&folder).await.map_err(failed)?;
        let committed = match half {
            Some(half) => {
                let main = &half.main;
                folders.finish_merge(&folder, &since, main, &agreed).await
            }
            None => folders.commit_all(&folder, &since, message, &agreed).await,
        };
        let committed = committed.map_err(failed)?;
        Ok(committed.commit.as_ref().map(sha))
    }

    async fn inspect(&self, work: &WorkPlace) -> Result<Vec<WeakId>, Failure> {
        let (folders, folder) = self.open(work).await?;
        let (_, repo) = self.linked.settings_of(&work.repo).await?;
        let main = main_of(&folders).await?;
        let command = repo.test.unwrap_or_default();
        inspect::weakened(&folders, &folder, &main, &command).await
    }

    async fn push(&self, work: &WorkPlace, commit: &Sha) -> Result<(), Failure> {
        let (folders, folder) = self.open(work).await?;
        let commit = commit_of(commit)?;
        let pushed = folders.push(&folder, &commit, &[], &[]).await;
        pushed.map_err(failed)
    }

    async fn remote(&self, work: &WorkPlace) -> Result<Option<Sha>, Failure> {
        let folders = self.linked.folders(&work.repo).await?;
        let store = folders.store();
        store.fetch().await.map_err(failed)?;
        let tip = store.tip(&work.branch).await.map_err(failed)?;
        Ok(tip.as_ref().map(sha))
    }

    async fn merge_main(&self, work: &WorkPlace, since: &Sha) -> Result<Merged, Failure> {
        let folders = self.linked.newest(&work.repo).await?;
        let folder = folder_of(&folders, work).await?;
        let (since, main) = (commit_of(since)?, main_of(&folders).await?);
        let merged = folders.merge_main(&folder, &since, &main).await;
        Ok(match merged.map_err(failed)? {
            MainMerged::Nothing => Merged::Nothing,
            MainMerged::Done(done) => Merged::Done {
                commit: done.commit.as_ref().map_or_else(|| sha(&since), sha),
                tree: tree_of(&done.tree),
            },
            MainMerged::Conflict { files, tree, .. } => Merged::Conflict {
                files: files
                    .iter()
                    .map(|file| clean(&file.to_string_lossy()))
                    .collect(),
                tree: tree_of(&tree),
            },
        })
    }

    async fn leave_merge(&self, work: &WorkPlace, head: Option<&Sha>) -> Result<(), Failure> {
        let (folders, folder) = self.open(work).await?;
        let undone = folders.undo_merge(&folder).await.map_err(failed)?;
        match (undone, head) {
            (Some(undone), Some(head)) if sha(&undone.to) != *head => Err(question(
                "The branch has other commits than before the merge of the main branch",
            )),
            _ => Ok(()),
        }
    }
}

async fn folder_of(folders: &WorkFolders, work: &WorkPlace) -> Result<WorkFolder, Failure> {
    let folder = folders.find(&work.branch).await.map_err(failed)?;
    folder.ok_or_else(|| question("The work folder is gone. It was moved or deleted"))
}

/// The newest commit of the main branch at the last fetch.
async fn main_of(folders: &WorkFolders) -> Result<Commit, Failure> {
    let name = &folders.store().repo().default_branch;
    let tip = folders.store().tip(name).await.map_err(failed)?;
    tip.ok_or_else(|| Failure {
        why: format!("The repo has no branch {} any more", clean(name)),
        again: true,
    })
}

/// The folder as if it was new, unless somebody has changed something in it. Files that
/// Git ignores don't count.
async fn untouched(folders: &WorkFolders, folder: &WorkFolder) -> Result<Option<Start>, Failure> {
    let main = main_of(folders).await?;
    let state = folders.state(folder, Some(&main)).await.map_err(failed)?;
    let is_new = state.head == Head::Branch(folder.branch().into())
        && state.doing.is_none()
        && state.changed == 0
        && state.untracked == 0
        && state.repos.is_empty()
        && state.unseen.is_empty()
        && state.ahead == Some(0);
    if !is_new {
        return Ok(None);
    }
    let newest = folders.newest(folder).await.map_err(failed)?;
    Ok(Some(start(&newest)))
}

fn start(newest: &crate::git::Newest) -> Start {
    Start {
        base: sha(&newest.commit),
        tree: tree_of(&newest.tree),
    }
}

fn sha(commit: &Commit) -> Sha {
    Sha(commit.to_string())
}

fn tree_of(tree: &crate::git::Tree) -> Tree {
    Tree(tree.to_string())
}

fn commit_of(sha: &Sha) -> Result<Commit, Failure> {
    Commit::parse(&sha.0).ok_or_else(|| question("Nobody knows which commit it is about"))
}

fn without_stop(text: &str) -> String {
    text.trim_end_matches('.').into()
}

#[cfg(test)]
mod tests;
