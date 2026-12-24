//! Ends a merge of main after its conflicts were solved.
//!
//! An agent can make the merge commit itself, with whatever files it likes, and
//! nobody can tell that from one of the user. So a merge that began here is
//! always looked at before its note goes, no matter who has ended it.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use super::aside::Aside;
use super::commit::{Committed, check_changed, refuse};
use super::create_commit::NewCommit;
use super::differ::{Change, differ};
use super::doubts::Look;
use super::error::GitError;
use super::half_merge::{HalfMerge, drop_note};
use super::lacking::lacking;
use super::markers::marked;
use super::refused::{Doubtful, Refused};
use super::repo::Commit;
use super::stand_in::StandIn;
use super::state::leads_to;
use super::switch::switch;
use super::tree::{Files, Purpose, tree_of};
use super::undo::look_anew;
use super::work_folder::{WorkFolder, WorkFolders};

impl WorkFolders {
    /// Commits the merge of `main` after its conflicts were solved, with all
    /// files as they are now. If someone else has made the merge commit, that is
    /// looked at in the same way, and files that have changed since go into one
    /// more commit.
    ///
    /// If a file lacks what main has changed in it, this asks with
    /// [`Refused::Dropped`]: also if its conflict was solved as it was before, or
    /// if somebody has changed the same lines again.
    ///
    /// `agreed` are files that were a [`Refused::Doubts`] or a
    /// [`Refused::Dropped`] before. It can be called again after a crash, with
    /// the same ones. They count for a path, whatever the reason and the content
    /// are by then. So once an agent has worked again, forget them and ask anew.
    /// No agent may be running.
    pub async fn finish_merge(
        &self,
        folder: &WorkFolder,
        since: &Commit,
        main: &Commit,
        agreed: &[PathBuf],
    ) -> Result<Committed, GitError> {
        let _lock = self.enter(folder).await?;
        let own = StandIn::of_folder(&self.store, &folder.path).await?;
        let tip = self.begin(&own, folder, since).await?;
        let Some(half) = self.waiting(&own, folder).await? else {
            return self.finished(&own, folder, [since, &tip], main).await;
        };
        if half.main != *main {
            return Err(Refused::NoMerge.into());
        }
        if !half.is_ready && !half.is_over {
            return Err(Refused::MergeCutOff.into());
        }
        if !leads_to(&own, &half.ours, &tip).await? {
            return Err(Refused::Rewritten(half.ours).into());
        }
        let files = self.files_now(&own, folder, Some(&half), &Purpose::Commit);
        let files = files.await?;
        let by_main = check_solved(&own, &half, &files, [since, &tip], agreed).await?;
        let commit = self.end(&own, folder, &half, &files, tip).await?;
        look_anew(&own, &by_main).await?;
        let rescued = Aside::of(folder).rescue(&own).await?;
        drop_note(&own, folder).await?;
        let done = self.done(&own, commit, None, files).await?;
        Ok(Committed { rescued, ..done })
    }

    /// Nothing waits here, so the merge is either done or never began.
    async fn finished(
        &self,
        own: &StandIn<'_>,
        folder: &WorkFolder,
        [since, tip]: [&Commit; 2],
        main: &Commit,
    ) -> Result<Committed, GitError> {
        if tip == since || !leads_to(own, main, tip).await? {
            return Err(Refused::NoMerge.into());
        }
        let files = self.files_now(own, folder, None, &Purpose::Look).await?;
        if files.tree != tree_of(own, tip).await? {
            return Err(Refused::OpenChanges.into());
        }
        self.done(own, tip.clone(), None, files).await
    }

    /// Returns the commit that ends the merge.
    async fn end(
        &self,
        own: &StandIn<'_>,
        folder: &WorkFolder,
        half: &HalfMerge,
        files: &Files,
        tip: Commit,
    ) -> Result<Commit, GitError> {
        let old = if half.is_over {
            tree_of(own, &tip).await?
        } else {
            half.tree.clone()
        };
        if half.is_over && files.tree == old {
            return Ok(tip);
        }
        check_changed(own, files, &old).await?;
        let main = &self.store.repo().default_branch;
        let (message, parents) = if half.is_over {
            (format!("Finish the merge of {main}\n"), vec![&tip])
        } else {
            let message = format!("Merge {main} into {}\n", folder.branch);
            (message, vec![&tip, &half.main])
        };
        let new = NewCommit {
            tree: &files.tree,
            parents: &parents,
            message: &message,
        };
        let commit = self.write_commit(own, folder, &new).await?;
        switch(own, folder, &tip, &commit, &self.deadline(folder)).await?;
        Ok(commit)
    }
}

/// Fails as long as the user or an agent has to look at something. Returns the
/// files that the merge has written.
async fn check_solved(
    own: &StandIn<'_>,
    half: &HalfMerge,
    files: &Files,
    commits: [&Commit; 2],
    agreed: &[PathBuf],
) -> Result<Vec<PathBuf>, GitError> {
    let olds = [&half.ours, &half.main].map(Commit::as_str);
    let marks = marked(own, &olds, &files.tree, &half.files).await?;
    refuse(marks, Refused::Markers)?;
    let by_main = differ(own, half.ours.as_str(), half.tree.as_str(), &[]).await?;
    let after = differ(own, half.tree.as_str(), files.tree.as_str(), &[]).await?;
    // A key asks first: whoever agrees to a file agrees to all about it.
    check_doubts(own, half, files, commits, [&by_main, &after], agreed).await?;
    let mut dropped = lacking(own, half, &files.tree).await?;
    dropped.retain(|path| !agreed.contains(path));
    refuse(dropped, Refused::Dropped)?;
    Ok(by_main.into_iter().map(|change| change.path).collect())
}

/// `by_main` is what main has changed, and `after` what was changed after the
/// merge began.
async fn check_doubts(
    own: &StandIn<'_>,
    half: &HalfMerge,
    files: &Files,
    commits: [&Commit; 2],
    [by_main, after]: [&[Change]; 2],
    agreed: &[PathBuf],
) -> Result<(), GitError> {
    let by_main: HashSet<&Path> = by_main.iter().map(|change| change.path.as_path()).collect();
    let after: HashSet<&Path> = after.iter().map(|change| change.path.as_path()).collect();
    let agreed: HashSet<&Path> = agreed.iter().map(PathBuf::as_path).collect();
    let look = Look {
        files,
        commits,
        rules: &[commits[0], &half.ours, &half.main],
    };
    // An agent that has committed the merge has added what main has added.
    let is_fine = |path: &Path, why| {
        let is_of_main = match why {
            Doubtful::Large(_) | Doubtful::Ignored => true,
            Doubtful::Private | Doubtful::Converted | Doubtful::Rescued { .. } => {
                !after.contains(path)
            }
        };
        agreed.contains(path) || (by_main.contains(path) && is_of_main)
    };
    refuse(look.doubts(own, is_fine).await?, Refused::Doubts)
}
