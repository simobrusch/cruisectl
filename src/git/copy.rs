//! The files of a commit in a folder of their own, so that nothing else can make tests
//! pass: no file that Git ignores, and none that an earlier run has left. It has a Git
//! folder of its own too, since tests can commit, and nobody may take that for the work
//! of the agent.

use std::fs;
use std::io::{self, ErrorKind};
use std::path::Path;

use super::agent::AgentGit;
use super::call::Call;
use super::error::GitError;
use super::files::on_disk;
use super::repo::Commit;
use super::staged::LeftBehind;
use super::stand_in::StandIn;
use super::state::check_idle;
use super::transfer::pack_with;
use super::tree::{Tree, tip_of, tree_of};
use super::work_folder::{WorkFolder, WorkFolders};

/// What [`WorkFolders::copy`] has made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Copied {
    /// The files in the copy.
    pub tree: Tree,
    /// For the sandbox of the tests.
    pub git: AgentGit,
}

impl WorkFolders {
    /// Writes the files that [`WorkFolders::commit_all`] would commit now into the empty
    /// folder `to`, as a checkout would. Submodules are empty there. The work folder stays
    /// as it is.
    ///
    /// The empty folder `git` becomes the Git folder for it: the branch is at the newest
    /// commit, and all files are staged. So Git knows also the new ones, and finds that no
    /// file has changed since. Nothing in it ever comes back.
    pub async fn copy(
        &self,
        folder: &WorkFolder,
        to: &Path,
        git: &Path,
    ) -> Result<Copied, GitError> {
        make_ready(to, git).await?;
        let _lock = self.enter(folder).await?;
        check_idle(&folder.data()).await?;
        let (own, files) = self.look(folder).await?;
        let tip = tip_of(&own, folder).await?;
        let objects = files.objects.as_deref();
        let place = CopyPlace { folder, to, git };
        self.write_copy(&own, &tip, files.tree, objects, place)
            .await
    }

    /// Writes exactly the files of this commit, whatever is in the work folder now. All
    /// else is as with [`WorkFolders::copy`].
    ///
    /// It only looks at commits, so an agent may be running.
    pub async fn copy_commit(
        &self,
        folder: &WorkFolder,
        commit: &Commit,
        to: &Path,
        git: &Path,
    ) -> Result<Copied, GitError> {
        make_ready(to, git).await?;
        self.check(folder).await?;
        let own = StandIn::of_folder(&self.store, &folder.path).await?;
        let tree = tree_of(&own, commit).await?;
        let place = CopyPlace { folder, to, git };
        self.write_copy(&own, commit, tree, None, place).await
    }

    /// The files of a commit.
    pub async fn tree_at(&self, folder: &WorkFolder, commit: &Commit) -> Result<Tree, GitError> {
        self.check(folder).await?;
        let own = StandIn::of_folder(&self.store, &folder.path).await?;
        tree_of(&own, commit).await
    }

    /// `objects` is where the new files are that no commit has yet.
    async fn write_copy(
        &self,
        own: &StandIn<'_>,
        tip: &Commit,
        tree: Tree,
        objects: Option<&Path>,
        CopyPlace { folder, to, git }: CopyPlace<'_>,
    ) -> Result<Copied, GitError> {
        let see = |call: Call| match objects {
            Some(objects) => call.with("GIT_OBJECT_DIRECTORY", objects),
            None => call,
        };
        let wanted = format!("{tip}\n{tree}\n{}", own.without_known().await?);
        let packed = pack_with(own, &wanted, None, see).await?;
        self.fill_repo(folder, git, tip, &packed, None).await?;
        // In an index of its own there are no marks of the user, such as those for files
        // that Git should not look at.
        let ask = async |words: &[&str]| {
            let call = own.words(words).long();
            let call = call.with("GIT_INDEX_FILE", git.join("index"));
            own.ask(&see(call.with("GIT_WORK_TREE", to))).await
        };
        ask(&["read-tree", tree.as_str()]).await?;
        // With the times of the files, or Git would have to look into each of them.
        ask(&["checkout-index", "--all", "--index"]).await?;
        Ok(Copied {
            tree,
            git: AgentGit {
                folder: to.into(),
                git: git.into(),
                reads: vec![self.objects()],
                submodules: Vec::new(),
                left_behind: LeftBehind::default(),
            },
        })
    }
}

/// Where a copy comes from and where it goes.
struct CopyPlace<'a> {
    folder: &'a WorkFolder,
    to: &'a Path,
    git: &'a Path,
}

/// Both folders have to be empty.
async fn make_ready(to: &Path, git: &Path) -> Result<(), GitError> {
    let (root, data) = (to.to_path_buf(), git.to_path_buf());
    on_disk(move || {
        for folder in [&root, &data] {
            check_empty(folder).map_err(|error| GitError::file(folder, &error))?;
        }
        let place = root.join(".git");
        fs::create_dir(&place).map_err(|error| GitError::file(&place, &error))
    })
    .await
}

/// Git leaves files that are there already as they are.
fn check_empty(folder: &Path) -> io::Result<()> {
    if fs::read_dir(folder)?.next().is_some() {
        return Err(ErrorKind::DirectoryNotEmpty.into());
    }
    Ok(())
}
