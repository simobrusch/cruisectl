//! Merges main into the branch of a story, and never rebases it.
//!
//! Git merges the commits without looking at a file or a setting, so nothing of
//! the repo runs. Only then do the files change.

use std::collections::HashSet;
use std::ffi::OsStr;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::path::PathBuf;

use super::aside::Aside;
use super::commit::Committed;
use super::create_commit::NewCommit;
use super::differ::differ;
use super::error::GitError;
use super::forms::{Same, changed_since};
use super::half_merge::{HalfMerge, drop_note};
use super::hunks::MARK;
use super::keep::keep;
use super::program::failure;
use super::put::Put;
use super::refused::Refused;
use super::repo::Commit;
use super::stand_in::StandIn;
use super::state::leads_to;
use super::switch::{check_staged, switch};
use super::tree::{Files, Purpose, Tree, sorted, tree_of};
use super::work_folder::{WorkFolder, WorkFolders};

/// What [`WorkFolders::merge_main`] has done.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MainMerged {
    /// The branch had all of main already.
    Nothing,
    Done(Committed),
    /// The files wait for someone to solve this, and nothing is committed. Go on
    /// with [`WorkFolders::finish_merge`] or [`WorkFolders::undo_merge`].
    Conflict {
        files: Vec<PathBuf>,
        /// All files, with the marks of the conflict in some of them.
        tree: Tree,
        /// Late work, as in [`Committed::rescued`].
        rescued: Vec<PathBuf>,
    },
}

impl WorkFolders {
    /// Merges `main`, which is a commit that [`Store::tip`](super::Store::tip)
    /// returned, into the branch at `since`. Everything has to be committed.
    ///
    /// After a crash it can be called again: what was done is told, and a merge
    /// that is still open is [`Refused::MergeWaits`]. No agent may be running.
    ///
    /// If a text in the folder has other ends of lines than Git gives it, main's
    /// version replaces it all the same. Its bytes are kept before that, like
    /// open changes: `git log --glob=refs/agent/kept` shows them.
    pub async fn merge_main(
        &self,
        folder: &WorkFolder,
        since: &Commit,
        main: &Commit,
    ) -> Result<MainMerged, GitError> {
        let _lock = self.enter(folder).await?;
        if !self.store.contains(main).await? {
            return Err(GitError::NoCommit(main.to_string()));
        }
        let own = StandIn::of_folder(&self.store, &folder.path).await?;
        if self.waiting(&own, folder).await?.is_some() {
            return Err(Refused::MergeWaits.into());
        }
        let tip = self.begin(&own, folder, since).await?;
        let has_main = leads_to(&own, main, &tip).await?;
        if has_main && tip == *since {
            return Ok(MainMerged::Nothing);
        }
        let files = self.files_now(&own, folder, None, &Purpose::Look).await?;
        if !has_main && tip != *since || files.tree != tree_of(&own, &tip).await? {
            return Err(Refused::OpenChanges.into());
        }
        if has_main {
            let done = self.done(&own, tip, None, files).await?;
            return Ok(MainMerged::Done(done));
        }
        check_staged(&own, &tip, &folder.data().join("index")).await?;
        let (tree, conflicts) = merged(&own, &tip, main).await?;
        let half = HalfMerge {
            ours: tip,
            main: main.clone(),
            tree,
            files: conflicts,
            is_ready: false,
            is_over: false,
            goes_back: false,
            kept: None,
        };
        // Some may be here from an earlier merge, without a place until now.
        let early = Aside::of(folder).rescue(&own).await?;
        self.apply(&own, folder, files, half, early).await
    }

    async fn apply(
        &self,
        own: &StandIn<'_>,
        folder: &WorkFolder,
        files: Files,
        half: HalfMerge,
        early: Vec<PathBuf>,
    ) -> Result<MainMerged, GitError> {
        // Until the note is there, nothing has changed.
        let put =
            Put::prepare(own, folder, &files, &half.tree, &HashSet::new(), Same::Text).await?;
        let put = if put.unlike.is_empty() {
            put
        } else {
            let kept = self.keep_bytes(own, folder, &files, &half, &put.unlike);
            kept.await?
        };
        if !half.files.is_empty() {
            half.begin(own, folder).await?;
            let written = put.run(own).await.map_err(cut_off)?;
            let half = HalfMerge {
                is_ready: true,
                ..half
            };
            half.save(folder).await.map_err(cut_off)?;
            return Ok(MainMerged::Conflict {
                files: half.files,
                tree: half.tree,
                rescued: sorted([early, written.rescued].concat()),
            });
        }
        let main = &self.store.repo().default_branch;
        let new = NewCommit {
            tree: &half.tree,
            parents: &[&half.ours, &half.main],
            message: &format!("Merge {main} into {}\n", folder.branch),
        };
        let commit = self.write_commit(own, folder, &new).await?;
        half.begin(own, folder).await?;
        let written = put.run(own).await.map_err(cut_off)?;
        let deadline = self.deadline(folder);
        let switched = switch(own, folder, &half.ours, &commit, &deadline).await;
        switched.map_err(cut_off)?;
        drop_note(own, folder).await?;
        let files = Files {
            tree: half.tree,
            left_out: sorted([files.left_out, written.stay].concat()),
            ..files
        };
        let done = self.done(own, commit, None, files).await?;
        Ok(MainMerged::Done(Committed {
            rescued: sorted([early, written.rescued].concat()),
            ..done
        }))
    }

    /// Keeps the bytes of these files, and gets the merge ready anew. This time
    /// each file has to be what was kept, byte for byte.
    async fn keep_bytes(
        &self,
        own: &StandIn<'_>,
        folder: &WorkFolder,
        files: &Files,
        half: &HalfMerge,
        unlike: &[PathBuf],
    ) -> Result<Put, GitError> {
        let purpose = Purpose::Keep(unlike.to_vec());
        let raw = self.files_now(own, folder, None, &purpose).await?;
        // Work that came meanwhile would be merged away, although it is kept.
        let more = differ(own, files.tree.as_str(), raw.tree.as_str(), &[]).await?;
        let more = more.into_iter().map(|change| change.path);
        let more = more.filter(|path| !unlike.contains(path));
        let changed = changed_since(own, &files.index, unlike).await?;
        let touched = sorted(changed.into_iter().chain(more).collect());
        if !touched.is_empty() {
            return Err(Refused::Touched(touched).into());
        }
        let stay = HashSet::new();
        let put = Put::prepare(own, folder, &raw, &half.tree, &stay, Same::Bytes).await?;
        keep(
            own,
            folder,
            &half.ours,
            &raw,
            Some(std::slice::from_ref(&files.tree)),
        )
        .await?;
        Ok(put)
    }
}

/// From here on the files are neither the old nor the new ones, so the user has
/// to know what helps.
pub(super) fn cut_off(error: GitError) -> GitError {
    Refused::Unfinished(Box::new(error)).into()
}

/// Merges two commits, and returns the files that are in conflict too.
///
/// Here Git looks for attributes in the folder that it runs in. Ours never runs
/// in a work folder, so `merge=union` there can't hide a conflict.
pub(super) async fn merged(
    own: &StandIn<'_>,
    ours: &Commit,
    main: &Commit,
) -> Result<(Tree, Vec<PathBuf>), GitError> {
    merged_with(own, ours, main, &["merge.conflictStyle=merge"]).await
}

/// The same, for [`parts`](super::hunks::parts): each conflict has the old lines
/// too, and marks that can't be a part of the text.
pub(super) async fn merged_for_parts(
    own: &StandIn<'_>,
    ours: &Commit,
    main: &Commit,
) -> Result<(Tree, Vec<PathBuf>), GitError> {
    let file = own.name("long-marks");
    let line = format!("* conflict-marker-size={MARK}\n");
    fs::write(&file, line).map_err(|error| GitError::file(&file, &error))?;
    let attributes = format!("core.attributesFile={}", file.display());
    let settings = ["merge.conflictStyle=diff3", &attributes];
    merged_with(own, ours, main, &settings).await
}

async fn merged_with(
    own: &StandIn<'_>,
    ours: &Commit,
    main: &Commit,
    settings: &[&str],
) -> Result<(Tree, Vec<PathBuf>), GitError> {
    let settings = settings.iter().flat_map(|setting| ["-c", *setting]);
    let words = [
        "-c",
        "merge.directoryRenames=true",
        "-c",
        "core.fsync=committed",
        "merge-tree",
        "--write-tree",
        "--name-only",
        "--no-messages",
        "-z",
        ours.as_str(),
        main.as_str(),
    ];
    let words: Vec<&str> = settings.chain(words).collect();
    let answer = own.answer(&own.words(&words).long()).await?;
    if !matches!(answer.code, Some(0 | 1)) {
        // An older one takes the words for the names of trees.
        let is_old = answer.code == Some(129) || answer.errors.contains("usage:");
        return Err(if is_old {
            Refused::GitTooOld.into()
        } else {
            failure(&answer)
        });
    }
    let mut parts = answer.text.split(|byte| *byte == 0);
    let tree = parts.next().map(String::from_utf8_lossy);
    let tree = tree.and_then(|tree| Tree::parse(&tree));
    let tree = tree.ok_or_else(|| failure(&answer))?;
    let files = parts.filter(|part| !part.is_empty());
    let mut files: Vec<PathBuf> = files
        .map(|path| PathBuf::from(OsStr::from_bytes(path)))
        .collect();
    files.sort();
    files.dedup();
    if answer.code == Some(1) && files.is_empty() {
        return Err(failure(&answer));
    }
    Ok((tree, files))
}
