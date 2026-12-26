//! What a reviewer gets: a copy of one commit, in which nobody works, and what that commit
//! has changed.

use super::failure::failed;
use super::{GitFolders, commit_of, folder_of, inspect, main_of, tree_of};
use crate::agent::AgentPlace;
use crate::domain::Sha;
use crate::domain::work::WorkPlace;
use crate::engine::works::{Changed, Failure};
use crate::git::GitError;

impl GitFolders {
    pub(super) async fn copy_for_review(
        &self,
        work: &WorkPlace,
        commit: &Sha,
    ) -> Result<AgentPlace, Failure> {
        let (folders, folder) = self.open(work).await?;
        if !folders.store().has_sandbox() {
            return Err(failed(GitError::NoSandbox));
        }
        let commit = commit_of(commit)?;
        let temps = self.temps.several().await?;
        let [copy, git, temp] = &temps;
        match folders.copy_commit(&folder, &commit, copy, git).await {
            // Who only reads runs nothing that needs a server.
            Ok(copied) => Ok(AgentPlace::new(&copied.git, temp.clone())),
            Err(error) => {
                self.temps.delete_all(&temps).await;
                Err(failed(error))
            }
        }
    }

    pub(super) async fn changed_by(
        &self,
        work: &WorkPlace,
        commit: &Sha,
    ) -> Result<Changed, Failure> {
        let folders = self.linked.folders(&work.repo).await?;
        let folder = folder_of(&folders, work).await?;
        let (commit, main) = (commit_of(commit)?, main_of(&folders).await?);
        let tree = folders.tree_at(&folder, &commit).await.map_err(failed)?;
        let files = inspect::changes(&folders, &folder, &main, &commit).await?;
        let tree = tree_of(&tree);
        Ok(Changed { tree, files })
    }
}
