//! Undoes a merge of main that is not done, after everything is kept elsewhere.

use std::collections::HashSet;
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use super::aside::Aside;
use super::differ::{Change, differ, read};
use super::error::GitError;
use super::forms::Same;
use super::half_merge::{HalfMerge, drop_note};
use super::keep::{keep, keep_ours};
use super::merge::cut_off;
use super::program::failure;
use super::put::{Put, Written};
use super::refused::Refused;
use super::repo::Commit;
use super::rules::ignored_in;
use super::stand_in::StandIn;
use super::state::{check_idle, leads_to, on_branch, own_tip};
use super::switch::switch;
use super::tree::{Files, Purpose, Tree, sorted, tip_of, tree_of};
use super::work_folder::{WorkFolder, WorkFolders};

/// What [`WorkFolders::undo_merge`] has done.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Undone {
    /// Where the branch and all files are again. If the user has rewritten the
    /// commit from before the merge, that is their new one.
    pub to: Commit,
    /// A commit with all files as they were. `None` if nobody had changed any
    /// since the merge. `git log --glob=refs/agent/kept` shows it.
    pub kept: Option<Commit>,
    /// What is still in the work folder, because it isn't in that commit: files
    /// that look like a key, those that Git can't have, those that Git ignores
    /// again, submodules with something in them, and other repos.
    pub left_out: Vec<PathBuf>,
    /// The commit from before the merge, if the branch no longer had it. It is
    /// kept too, since `to` lacks what was in it.
    pub taken_back: Option<Commit>,
    /// Late work, as in [`Committed::rescued`](super::Committed::rescued). If it
    /// was there before the undo, it is in `kept` under this name.
    pub rescued: Vec<PathBuf>,
}

/// What [`WorkFolders::keep_open_changes`] has kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeptChanges {
    /// `None` if there was nothing to keep.
    pub commit: Option<Commit>,
    /// Files that are not in it: those that look like a key, those that Git
    /// can't have, submodules with something in them, and other repos.
    pub left_out: Vec<PathBuf>,
    /// Files that the user told Git not to look at. They aren't in it either.
    pub hidden: Vec<PathBuf>,
    /// Files that Git takes as unchanged, although it has them in another form,
    /// for example with other ends of lines. What is in the folder is nowhere
    /// else byte for byte.
    pub converted: Vec<PathBuf>,
}

impl WorkFolders {
    /// Keeps everything that isn't committed in a commit that no branch has,
    /// and changes neither files nor the index. `None` if there is nothing.
    /// Files that Git ignores and those that look like a key are not in it.
    ///
    /// It reads every file that Git knows: with 50,000 files about 3 s, and 8 s
    /// if all of them have other ends of lines than in Git.
    ///
    /// The commit stays until the work folder is removed, and the user is asked
    /// before that. A second parent has what was staged, if that is different.
    pub async fn keep_open_changes(&self, folder: &WorkFolder) -> Result<KeptChanges, GitError> {
        let _lock = self.enter(folder).await?;
        check_idle(&folder.data()).await?;
        let own = StandIn::of_folder(&self.store, &folder.path).await?;
        if !on_branch(&own, &folder.branch).await? {
            return Err(GitError::OtherHead);
        }
        let tip = tip_of(&own, folder).await?;
        let half = self.read_half(&own, folder).await?;
        let files = self.files_now(&own, folder, half.as_ref(), &Purpose::KeepOpen);
        let files = files.await?;
        let known = [tree_of(&own, &tip).await?];
        let commit = keep(&own, folder, &tip, &files, Some(&known)).await?;
        Ok(KeptChanges {
            commit,
            left_out: not_kept(files.left_out, files.submodules),
            hidden: files.hidden,
            converted: files.converted,
        })
    }

    /// Puts all files and the branch back to where they were before a merge of
    /// main that isn't done, or that someone else has ended and nobody has
    /// looked at ([`HalfMerge::is_over`]). `None` if there is no such merge, and
    /// then nothing changes. Everything that would be lost is kept first, also
    /// commits that were made since. After a crash or a
    /// [`Refused::Unfinished`], it can be called again.
    ///
    /// Files that Git ignores and those that look like a key stay where they
    /// are. If one is in the way, this fails and no file has changed.
    pub async fn undo_merge(&self, folder: &WorkFolder) -> Result<Option<Undone>, GitError> {
        let _lock = self.enter(folder).await?;
        let own = StandIn::of_folder(&self.store, &folder.path).await?;
        let Some(half) = self.waiting(&own, folder).await? else {
            return Ok(None);
        };
        check_idle(&folder.data()).await?;
        if !on_branch(&own, &folder.branch).await? {
            return Err(GitError::OtherHead);
        }
        let tip = tip_of(&own, folder).await?;
        let (half, taken_back) = from_branch(&own, half, &tip).await?;
        let aside = Aside::of(folder);
        aside.put_back(None).await?;
        let early = aside.rescue(&own).await?;
        let to = tree_of(&own, &half.ours).await?;
        let touched = differ(&own, half.tree.as_str(), to.as_str(), &[]).await?;
        let touched: Vec<_> = touched.into_iter().map(|change| change.path).collect();
        let purpose = Purpose::Keep(touched.clone());
        let files = self.files_now(&own, folder, Some(&half), &purpose);
        let files = files.await?;
        let kept = keep_half(&own, folder, &half, &tip, &files, &to).await?;
        let new: Vec<PathBuf> = files.new.iter().map(|(path, _)| path.clone()).collect();
        let stay = ignored_in(&own, &[&half.ours], &new).await?;
        // Before the note: if this fails, the merge can still be finished.
        let put = Put::prepare(&own, folder, &files, &to, &stay, Same::Bytes).await?;
        let half = HalfMerge {
            is_ready: false,
            goes_back: true,
            kept: kept.clone(),
            ..half
        };
        half.save(folder).await?;
        let back = self
            .go_back(&own, folder, (put, &touched), &half, &tip)
            .await;
        let written = back.map_err(cut_off)?;
        let left_out = [files.left_out, stay.into_iter().collect()].concat();
        Ok(Some(Undone {
            to: half.ours,
            kept,
            left_out: not_kept(left_out, written.stay),
            taken_back,
            rescued: sorted([early, written.rescued].concat()),
        }))
    }

    async fn go_back(
        &self,
        own: &StandIn<'_>,
        folder: &WorkFolder,
        (put, touched): (Put, &[PathBuf]),
        half: &HalfMerge,
        tip: &Commit,
    ) -> Result<Written, GitError> {
        let written = put.run(own).await?;
        unstage(own, tip).await?;
        if *tip != half.ours {
            switch(own, folder, tip, &half.ours, &self.deadline(folder)).await?;
        }
        look_anew(own, touched).await?;
        self.end_agent(own, folder, &half.ours).await?;
        drop_note(own, folder).await?;
        Ok(written)
    }

    /// Or else the commits that it made in the merge would come back.
    async fn end_agent(
        &self,
        own: &StandIn<'_>,
        folder: &WorkFolder,
        ours: &Commit,
    ) -> Result<(), GitError> {
        let git = self.agent_of(&folder.branch);
        if !git.exists() {
            return Ok(());
        }
        let agent = StandIn::of_agent(&self.store, &git).await?;
        match own_tip(&agent, &folder.branch).await? {
            Some(theirs) if !leads_to(own, &theirs, ours).await? => {
                self.set_aside(&folder.branch).await.map(drop)
            }
            _ => Ok(()),
        }
    }
}

/// The merge as it is to be undone. The commit from before may be rewritten, and
/// the new one pushed: then the newest one takes its place, and the old one is
/// kept and returned too.
async fn from_branch(
    own: &StandIn<'_>,
    half: HalfMerge,
    tip: &Commit,
) -> Result<(HalfMerge, Option<Commit>), GitError> {
    let is_there = leads_to(own, &half.ours, tip).await?;
    let ours = if is_there { &half.ours } else { tip }.clone();
    if is_pushed(own, [&ours, &half.main], tip).await? {
        return Err(Refused::Pushed.into());
    }
    let taken_back = keep_ours(own, &half, tip).await?;
    Ok((HalfMerge { ours, ..half }, taken_back))
}

/// Whether the remote has any commit that was made since the merge began, or
/// may have it from a push that nobody knows the end of. Those of main don't
/// count.
async fn is_pushed(
    own: &StandIn<'_>,
    [ours, main]: [&Commit; 2],
    tip: &Commit,
) -> Result<bool, GitError> {
    let made = format!("{tip}\n^{ours}\n^{main}\n");
    let sent = own.sent().await?;
    let sent: String = sent.iter().map(|commit| format!("^{commit}\n")).collect();
    let only_here = made.clone() + &own.without_known().await? + &sent;
    let count = async |list: &str| {
        let call = own.call(["rev-list", "--count", "--stdin"]).long();
        own.ask(&call.input(own.list(list.as_bytes())?)).await
    };
    Ok(count(&made).await? != count(&only_here).await?)
}

fn not_kept(files: Vec<PathBuf>, submodules: Vec<PathBuf>) -> Vec<PathBuf> {
    sorted([files, submodules].concat())
}

/// Keeps the files of a half merge, unless Git has all of them already.
async fn keep_half(
    own: &StandIn<'_>,
    folder: &WorkFolder,
    half: &HalfMerge,
    tip: &Commit,
    files: &Files,
    to: &Tree,
) -> Result<Option<Commit>, GitError> {
    let mut known = vec![half.tree.clone()];
    if !half.is_ready {
        // Some files were written and others were not.
        known.push(to.clone());
    }
    let mut has_tip = *tip == half.ours;
    if let Some(kept) = &half.kept {
        known.push(tree_of(own, kept).await?);
        has_tip = has_tip || leads_to(own, tip, kept).await?;
    }
    // The branch goes back, so something else has to name its commits.
    let known = has_tip.then_some(known.as_slice());
    let kept = keep(own, folder, tip, files, known).await?;
    Ok(kept.or(half.kept.clone()))
}

/// Lets Git forget how big these files were and when it has looked at them. We
/// wrote them, and it would take one with other ends of lines as changed.
pub(super) async fn look_anew(own: &StandIn<'_>, paths: &[PathBuf]) -> Result<(), GitError> {
    let paths: HashSet<&Path> = paths.iter().map(PathBuf::as_path).collect();
    let list = own.call(["ls-files", "-z", "-v", "--stage"]).long();
    let list = own.ask(&list).await?;
    let mut lines = Vec::new();
    for line in list.split(|byte| *byte == 0) {
        // Files that the user hides have another letter, and we wrote none.
        let Some(entry) = line.strip_prefix(b"H ") else {
            continue;
        };
        let tab = entry.iter().position(|byte| *byte == b'\t');
        let path = tab.map(|tab| Path::new(OsStr::from_bytes(&entry[tab + 1..])));
        if path.is_some_and(|path| paths.contains(path)) {
            lines.extend([entry, b"\0"].concat());
        }
    }
    if lines.is_empty() {
        return Ok(());
    }
    let words = ["update-index", "-z", "--index-info"];
    own.ask(&own.call(words).input(own.list(&lines)?)).await?;
    let call = own.call(["update-index", "-q", "--refresh"]).long();
    let answer = own.answer(&call).await?;
    // Ends with 1 if some differ.
    if matches!(answer.code, Some(0 | 1)) {
        return Ok(());
    }
    Err(failure(&answer))
}

/// Puts the index back to the commit where it is different. The user's marks on
/// files stay.
async fn unstage(own: &StandIn<'_>, tip: &Commit) -> Result<(), GitError> {
    let words = ["diff-index", "--cached", "--raw", "-z", "--no-abbrev"];
    let words = [&words[..], &["--no-renames", tip.as_str(), "--"]].concat();
    let changes = read(&own.ask(&own.words(&words)).await?)?;
    if changes.is_empty() {
        return Ok(());
    }
    let lines: Vec<u8> = changes.iter().flat_map(Change::back_in_index).collect();
    let words = ["update-index", "--replace", "-z", "--index-info"];
    let call = own.call(words).input(own.list(&lines)?);
    own.ask(&call).await.map(drop)
}
