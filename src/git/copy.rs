//! The files of a commit in a folder of their own, so that nothing else can make tests
//! pass: no file that Git ignores, and none that an earlier run has left.

use std::fs;
use std::io::{self, ErrorKind};
use std::path::Path;

use uuid::Uuid;

use super::error::GitError;
use super::files::on_disk;
use super::state::check_idle;
use super::tree::Tree;
use super::work_folder::{WorkFolder, WorkFolders};

impl WorkFolders {
    /// Writes the files that [`WorkFolders::commit_all`] would commit now into this empty
    /// folder, as a checkout would, and returns what they are. It has an empty `.git`, for
    /// the Git folder of an agent, and submodules are empty too. The work folder stays as
    /// it is.
    pub async fn copy(&self, folder: &WorkFolder, to: &Path) -> Result<Tree, GitError> {
        let root = to.to_path_buf();
        on_disk(move || make_ready(&root).map_err(|error| GitError::file(&root, &error))).await?;
        let _lock = self.enter(folder).await?;
        check_idle(&folder.data()).await?;
        let (own, files) = self.look(folder).await?;
        // In an index of its own there are no marks of the user, such as those for files
        // that Git should not look at.
        let index = own.name(&Uuid::new_v4().to_string());
        let ask = async |words: &[&str]| {
            let call = own.words(words).long().with("GIT_INDEX_FILE", &index);
            let call = call.with("GIT_WORK_TREE", to);
            let call = match &files.objects {
                Some(objects) => call.with("GIT_OBJECT_DIRECTORY", objects),
                None => call,
            };
            own.ask(&call).await
        };
        ask(&["read-tree", files.tree.as_str()]).await?;
        ask(&["checkout-index", "--all"]).await?;
        Ok(files.tree)
    }
}

/// Git leaves files that are there already as they are.
fn make_ready(folder: &Path) -> io::Result<()> {
    if fs::read_dir(folder)?.next().is_some() {
        return Err(ErrorKind::DirectoryNotEmpty.into());
    }
    fs::create_dir(folder.join(".git"))
}
