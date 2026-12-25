//! The newest commit of a story, to find out what a step did before it was cut off.

use super::blobs::one_line;
use super::error::GitError;
use super::repo::Commit;
use super::stand_in::StandIn;
use super::tree::{Tree, tip_of, tree_of};
use super::work_folder::{WorkFolder, WorkFolders};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Newest {
    pub commit: Commit,
    /// A merge has two, first the one of the branch.
    pub parents: Vec<Commit>,
    /// The files of the commit, whatever is in the work folder.
    pub tree: Tree,
}

impl WorkFolders {
    /// The newest commit on the branch of the story, whatever is checked out. One that
    /// an agent has made counts once it was imported.
    pub async fn newest(&self, folder: &WorkFolder) -> Result<Newest, GitError> {
        self.check(folder).await?;
        self.finish_import(folder).await?;
        let own = StandIn::of_folder(&self.store, &folder.path).await?;
        let commit = tip_of(&own, folder).await?;
        let call = own.call(["rev-list", "--parents", "--max-count=1", commit.as_str()]);
        let line = one_line(&own.ask(&call).await?);
        let parents = line.split(' ').skip(1).filter_map(Commit::parse);
        Ok(Newest {
            parents: parents.collect(),
            tree: tree_of(&own, &commit).await?,
            commit,
        })
    }

    /// The work folder of this branch, if there is one.
    pub async fn find(&self, branch: &str) -> Result<Option<WorkFolder>, GitError> {
        self.check_name(branch)?;
        let folder = self.folder_of(branch);
        match self.check(&folder).await {
            Ok(()) => Ok(Some(folder)),
            Err(GitError::Missing(_)) => Ok(None),
            Err(error) => Err(error),
        }
    }
}
