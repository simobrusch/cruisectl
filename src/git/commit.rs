//! Commits all files of a work folder, as the user.

use std::path::{Path, PathBuf};

use super::agreed_files::AgreedFiles;
use super::compare::parted;
use super::create_commit::{Author, NewCommit};
use super::differ::{Change, differ};
use super::doubts::Look;
use super::error::GitError;
use super::filters::{QUESTION, with_filter};
use super::import::Imported;
use super::markers::marked;
use super::nested::with_ends;
use super::refused::Refused;
use super::repo::Commit;
use super::stand_in::StandIn;
use super::state::{check_idle, leads_to, on_branch};
use super::switch::switch;
use super::tree::{Files, Purpose, Tree, tip_of, tree_of};
use super::work_folder::{WorkFolder, WorkFolders};

/// What [`WorkFolders::commit_all`] and the merge of main have done.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Committed {
    /// The newest commit of the branch. `None` if nothing has changed.
    pub commit: Option<Commit>,
    /// All its files.
    pub tree: Tree,
    /// New files that no commit takes: those that look like a key or a login,
    /// and those that Git can't have. Also the folders of other repos, and of
    /// old submodules with something in them. Files that Git ignores aren't here.
    pub left_out: Vec<PathBuf>,
    /// Files that the user told Git not to look at. The commit has them as they
    /// were before, whatever is in the work folder.
    pub hidden: Vec<PathBuf>,
    /// Only after a merge: files with work that someone wrote to an old version
    /// after it was replaced. They are next to the file, such as
    /// `total.rs.cruisectl-1`, and the next commit asks about them with
    /// [`Doubtful::Rescued`](super::Doubtful::Rescued), or leaves them out if
    /// they look like a key. One for which there was no place is still in the Git
    /// folder, under this path.
    pub rescued: Vec<PathBuf>,
    /// The user wants signed commits, but this one has no signature: it would
    /// have needed an answer, such as a passphrase.
    pub lacks_signature: bool,
}

impl WorkFolders {
    /// Commits all files that Git doesn't ignore. Commits of the agent since
    /// `since` stay, and then the newest one is returned even if there is
    /// nothing to add. So it can be called again after a crash.
    ///
    /// `agreed` is the answer to a [`Refused::Doubts`] or [`Refused::Markers`]
    /// from before. No agent may be running. If this fails, no file and no branch
    /// has changed, but the agent's commits can be on the branch already.
    pub async fn commit_all(
        &self,
        folder: &WorkFolder,
        since: &Commit,
        message: &str,
        agreed: &AgreedFiles,
    ) -> Result<Committed, GitError> {
        let message = readable(message);
        if message.is_empty() {
            return Err(Refused::NoMessage.into());
        }
        let _lock = self.enter(folder).await?;
        let own = StandIn::of_folder(&self.store, &folder.path).await?;
        if self.waiting(&own, folder).await?.is_some() {
            return Err(Refused::MergeWaits.into());
        }
        let tip = self.begin(&own, folder, since).await?;
        let files = self.files_now(&own, folder, None, &Purpose::Commit);
        let files = files.await?;
        agreed.check_tested(&files.tree)?;
        let old = tree_of(&own, &tip).await?;
        let start = tree_of(&own, since).await?;
        let mut olds = vec![start.to_string()];
        // Main may have come in with a commit of the user, also an older one.
        let main = self.store.tip(&self.store.repo().default_branch).await?;
        if let Some(main) = main {
            olds.extend(
                parted(&own, &main, &tip)
                    .await?
                    .map(|main| main.to_string()),
            );
        }
        let olds: Vec<&str> = olds.iter().map(String::as_str).collect();
        refuse(
            marked(&own, &olds, &files.tree, &[], &agreed.examples).await?,
            Refused::Markers,
        )?;
        let look = Look {
            files: &files,
            commits: [since, &tip],
            rules: &[since],
        };
        let is_agreed = |path: &Path, _| agreed.has_doubt(path);
        refuse(look.doubts(&own, is_agreed).await?, Refused::Doubts)?;
        if files.tree == old {
            return self.done(&own, tip, Some(since), files).await;
        }
        check_changed(&own, &files, &old).await?;
        let new = NewCommit {
            tree: &files.tree,
            parents: &[&tip],
            message: &message,
        };
        let commit = self.write_commit(&own, folder, &new).await?;
        switch(&own, folder, &tip, &commit, &self.deadline(folder)).await?;
        self.done(&own, commit, None, files).await
    }

    /// Takes over the commits of the agent, and returns the newest one of the
    /// branch. Fails if that doesn't come after `since`.
    pub(super) async fn begin(
        &self,
        own: &StandIn<'_>,
        folder: &WorkFolder,
        since: &Commit,
    ) -> Result<Commit, GitError> {
        check_idle(&folder.data()).await?;
        if !on_branch(own, &folder.branch).await? {
            return Err(GitError::OtherHead);
        }
        let deadline = self.deadline(folder);
        match self.import_locked(folder, &[], &deadline).await? {
            Imported::Diverged { .. } => return Err(Refused::Rewritten(since.clone()).into()),
            Imported::NeedsYou { .. } => return Err(GitError::AgentWork),
            Imported::Nothing | Imported::Commits { .. } => {}
        }
        let tip = tip_of(own, folder).await?;
        if leads_to(own, since, &tip).await? {
            return Ok(tip);
        }
        Err(Refused::Rewritten(since.clone()).into())
    }

    /// `since` is only given if there may be no new commit.
    pub(super) async fn done(
        &self,
        own: &StandIn<'_>,
        commit: Commit,
        since: Option<&Commit>,
        files: Files,
    ) -> Result<Committed, GitError> {
        let commit = Some(commit).filter(|commit| Some(commit) != since);
        let lacks_signature = match &commit {
            Some(commit) => self.lacks_signature(own, commit).await?,
            None => false,
        };
        Ok(Committed {
            commit,
            tree: files.tree,
            left_out: files.left_out,
            hidden: files.hidden,
            rescued: Vec::new(),
            lacks_signature,
        })
    }

    pub(super) async fn write_commit(
        &self,
        own: &StandIn<'_>,
        folder: &WorkFolder,
        new: &NewCommit<'_>,
    ) -> Result<Commit, GitError> {
        let author = Author::read(&self.store, folder).await?;
        let commit = new.write(own, &author).await?;
        self.signed(own, folder, commit, &author).await
    }
}

/// Fails if there is anything in this list.
pub(super) fn refuse<T>(found: Vec<T>, why: fn(Vec<T>) -> Refused) -> Result<(), GitError> {
    if found.is_empty() {
        return Ok(());
    }
    Err(why(found).into())
}

/// Fails if a file that isn't as in `old` belongs to a filter: without that, it
/// would be saved in the wrong form.
pub(super) async fn check_changed(
    own: &StandIn<'_>,
    files: &Files,
    old: &Tree,
) -> Result<(), GitError> {
    let changes = differ(own, old.as_str(), files.tree.as_str(), &[]).await?;
    let changed = changes.into_iter().filter(Change::is_there);
    let changed: Vec<PathBuf> = changed.map(|change| change.path).collect();
    let call = own.call(QUESTION).with("GIT_INDEX_FILE", &files.index);
    let answer = own
        .ask(&call.input(own.list(&with_ends(&changed))?))
        .await?;
    match with_filter(&answer).into_iter().next() {
        Some(file) => Err(GitError::NeedsFilter(file)),
        None => Ok(()),
    }
}

/// Messages come from an agent or a ticket.
fn readable(message: &str) -> String {
    let is_fine = |c: &char| ['\n', '\t'].contains(c) || !c.is_control();
    let message: String = message.chars().filter(is_fine).collect();
    let message = message.trim();
    if message.is_empty() {
        return String::new();
    }
    format!("{message}\n")
}
