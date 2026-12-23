//! Pushes the branch of a story, and nothing else.

use super::error::GitError;
use super::filters::check_filters;
use super::lost::{LostCommit, lines, lost_commits};
use super::program::failure;
use super::repo::Commit;
use super::run::Output;
use super::stand_in::StandIn;
use super::state::{check_idle, own_tip};
use super::work_folder::{WorkFolder, WorkFolders, is_shared};

/// Another branch that the remote has deleted, with those of its commits that the
/// story is based on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeletedBranch {
    pub name: String,
    pub commits: Vec<LostCommit>,
}

impl WorkFolders {
    /// Sends `commit` to the branch of the same name at the linked address.
    /// `commit` is the one that was looked at before, and it has to be the
    /// newest one of the branch. Never with force: if the remote has other
    /// commits, it is [`GitError::Rejected`]. Commits of an agent have to be
    /// imported first.
    ///
    /// If the remote has rewritten another branch that this one is based on, it
    /// is [`GitError::Removed`]: the push would bring the old commits back. If it
    /// has deleted that branch, it is [`GitError::Deleted`], and the push needs
    /// `agreed` with the IDs of all commits in there. If there are others by
    /// now, all are returned again.
    pub async fn push(
        &self,
        folder: &WorkFolder,
        commit: &Commit,
        agreed: &[Commit],
    ) -> Result<(), GitError> {
        let branch = folder.branch.as_str();
        if is_shared(self.store.repo(), branch) {
            return Err(GitError::Protected(branch.to_string()));
        }
        let lock = self.enter(folder).await?;
        check_idle(&folder.data()).await?;
        let own = StandIn::of_folder(&self.store, &folder.path).await?;
        if own_tip(&own, branch).await?.as_ref() != Some(commit) {
            return Err(GitError::BranchMoved);
        }
        // Commits of others that came by hand are not new.
        self.store.fetch().await?;
        let known = self.store.without_known().await?;
        self.check_removed(&own, folder, commit, &known, agreed)
            .await?;
        check_filters(&own, commit, &known).await?;
        let remote = self.store.ask_remote(branch).await?;
        let default = remote.default_branch.ok_or(GitError::NoDefaultBranch)?;
        if default == branch {
            return Err(GitError::Protected(branch.to_string()));
        }
        if remote.tip.as_ref() == Some(commit) {
            return Ok(());
        }
        // The commit, not the name of the branch: that can move meanwhile.
        let target = format!("{commit}:refs/heads/{branch}");
        let words = [
            "push",
            "--porcelain",
            "--no-verify",
            "--no-signed",
            "--no-follow-tags",
            "--recurse-submodules=no",
            "--receive-pack=git-receive-pack",
            "--",
            self.store.repo().address.as_str(),
            &target,
        ];
        let call = own.adopt(self.store.call_remote(words).await?).keep(&lock);
        outcome(&own.answer(&call).await?, &target)?;
        // The push is done. If this fails, the next fetch makes up for it.
        if let Err(error) = self.store.fetch().await {
            tracing::warn!("could not fetch what was pushed: {error}");
        }
        Ok(())
    }

    /// Fails if the push would bring back what the remote has removed.
    async fn check_removed(
        &self,
        own: &StandIn<'_>,
        folder: &WorkFolder,
        commit: &Commit,
        known: &str,
        agreed: &[Commit],
    ) -> Result<(), GitError> {
        let store = &self.store;
        let back = store.brought_back(own, commit, &folder.branch, known);
        let back = back.await?;
        if back.rewritten > 0 {
            return Err(GitError::Removed {
                count: back.rewritten,
                branch: folder.branch.clone(),
            });
        }
        let mut ids = back.deleted.iter().flat_map(|(_, commits)| commits);
        if ids.all(|id| agreed.contains(id)) {
            return Ok(());
        }
        let mut branches = Vec::new();
        for (name, ids) in back.deleted {
            let commits = lost_commits(own, &["--no-walk"], &lines(&ids), None).await?;
            branches.push(DeletedBranch { name, commits });
        }
        Err(GitError::Deleted(branches))
    }
}

/// Reads lines such as `!<tab>from:to<tab>[rejected] (fetch first)`.
fn outcome(answer: &Output, target: &str) -> Result<(), GitError> {
    let text = String::from_utf8_lossy(&answer.text);
    let mut lines = text.lines().map(|line| line.splitn(3, '\t'));
    let line = lines.find_map(|mut parts| {
        let (sign, names, note) = (parts.next()?, parts.next()?, parts.next()?);
        (names == target).then(|| (sign.to_string(), note.to_string()))
    });
    match line {
        Some((sign, _)) if answer.code == Some(0) && sign != "!" => Ok(()),
        Some((sign, note)) if sign == "!" => {
            let note: String = note.chars().filter(|c| !c.is_control()).collect();
            Err(GitError::Rejected(note))
        }
        _ => Err(failure(answer)),
    }
}
