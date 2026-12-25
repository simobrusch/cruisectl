//! Forgets a merge of main that the user has sorted out by hand.
//!
//! No look at the files can tell for sure whether a merge was thrown away. So
//! nothing here guesses: what is still open is shown, and the user decides.

use std::path::PathBuf;

use super::aside::Aside;
use super::error::GitError;
use super::half_merge::{HalfMerge, drop_note};
use super::keep::keep_ours;
use super::lacking::lacking;
use super::markers::{MarkedFile, marked};
use super::missing::MissingChange;
use super::refused::Refused;
use super::repo::Commit;
use super::stand_in::StandIn;
use super::state::{check_idle, on_branch};
use super::status::paths_in;
use super::tree::{Purpose, Tree, tip_of, tree_of};
use super::work_folder::{WorkFolder, WorkFolders};

/// What is left to do in a merge of main. Hand it to
/// [`WorkFolders::forget_merge`] to forget the merge all the same.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StillOpen {
    /// Files with marks of a conflict, in the work folder or on the branch.
    pub marks: Vec<MarkedFile>,
    /// What main has changed, but the branch or the work folder lacks. A file is
    /// here twice if it lacks something in both, but not the same.
    pub lacking: Vec<MissingChange>,
    /// The newest commit of the branch and all files in the work folder, as they
    /// were for this look.
    pub tip: Commit,
    pub tree: Tree,
}

/// What [`WorkFolders::forget_merge`] has done.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForgottenMerge {
    /// The commit from before the merge, if the branch no longer has it. It is
    /// kept under `refs/agent/kept`.
    pub taken_back: Option<Commit>,
    /// Late work, as in [`Committed::rescued`](super::Committed::rescued).
    pub rescued: Vec<PathBuf>,
}

impl WorkFolders {
    /// Forgets a merge of main that is still open, for a user who has sorted it
    /// out by hand. No branch changes and no file of the user: they are what the
    /// next commit takes. Only what a crash in the middle of the merge has moved
    /// away comes back. `None` if no merge is open.
    ///
    /// Without `agreed`, it is [`Refused::StillOpen`] as long as something is
    /// open. Hand that in to go on. If any file has changed since, it asks again.
    /// No agent may be running.
    pub async fn forget_merge(
        &self,
        folder: &WorkFolder,
        agreed: Option<&StillOpen>,
    ) -> Result<Option<ForgottenMerge>, GitError> {
        let _lock = self.enter(folder).await?;
        let own = StandIn::of_folder(&self.store, &folder.path).await?;
        let Some(half) = self.waiting(&own, folder).await? else {
            return Ok(None);
        };
        check_idle(&folder.data()).await?;
        self.take_over(folder).await?;
        if !on_branch(&own, &folder.branch).await? {
            return Err(GitError::OtherHead);
        }
        let tip = tip_of(&own, folder).await?;
        // Otherwise the next commit would delete them.
        let names = own.call(["ls-tree", "-r", "-z", "--name-only", tip.as_str()]);
        let names = own.ask(&names.long()).await?;
        let aside = Aside::of(folder);
        aside.put_back(Some(paths_in(&names).collect())).await?;
        let open = self.still_open(&own, folder, &half, tip).await?;
        let is_settled = open.marks.is_empty() && open.lacking.is_empty();
        if !is_settled && agreed != Some(&open) {
            return Err(Refused::StillOpen(open).into());
        }
        let taken_back = keep_ours(&own, &half, &open.tip).await?;
        let rescued = aside.rescue(&own).await?;
        drop_note(&own, folder).await?;
        Ok(Some(ForgottenMerge {
            taken_back,
            rescued,
        }))
    }

    async fn still_open(
        &self,
        own: &StandIn<'_>,
        folder: &WorkFolder,
        half: &HalfMerge,
        tip: Commit,
    ) -> Result<StillOpen, GitError> {
        let files = self.files_now(own, folder, Some(half), &Purpose::Commit);
        let tree = files.await?.tree;
        let branch = tree_of(own, &tip).await?;
        let olds = [&half.ours, &half.main].map(Commit::as_str);
        let (mut marks, mut lacks) = (Vec::new(), Vec::new());
        // The branch can have all while the files are the old ones, if an undo was
        // cut off. The next commit would take back what main has changed.
        for files in [&tree, &branch] {
            marks.extend(marked(own, &olds, files, &half.files, &[]).await?);
            lacks.extend(lacking(own, half, files).await?);
        }
        // Of the same path, the one of the work folder stays the first.
        marks.sort_by(|one, other| one.path.cmp(&other.path));
        marks.dedup();
        lacks.sort_by(|one, other| one.path.cmp(&other.path));
        lacks.dedup();
        Ok(StillOpen {
            marks,
            lacking: lacks,
            tip,
            tree,
        })
    }
}
