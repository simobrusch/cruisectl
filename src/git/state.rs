//! How far the work in a work folder is.

use std::path::{Path, PathBuf};
use std::time::Duration;

use jiff::Timestamp;
use tokio::time::timeout;

use super::error::{Busy, GitError, Operation};
use super::files::{on_disk, stream};
use super::nested::{NestedRepo, guard};
use super::program::failure;
use super::repo::Commit;
use super::stand_in::StandIn;
pub use super::status::Head;
use super::status::{Index, Status};
use super::submodules::index;
use super::walk::Place;
use super::work_folder::{WorkFolder, WorkFolders};

/// Files in the Git data that show what is under way.
const SIGNS: [(&str, Operation); 7] = [
    ("rebase-merge", Operation::Rebase),
    ("rebase-apply", Operation::Rebase),
    ("MERGE_HEAD", Operation::Merge),
    ("CHERRY_PICK_HEAD", Operation::CherryPick),
    ("REVERT_HEAD", Operation::Revert),
    ("sequencer", Operation::Series),
    ("BISECT_LOG", Operation::Bisect),
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkState {
    pub head: Head,
    /// The commit that is checked out, which [`WorkFolders::push`] takes.
    /// `None` before the first one of a branch.
    pub commit: Option<Commit>,
    pub doing: Option<Operation>,
    /// Files with changes that are not committed. Counts files that Git was
    /// told not to look at, and repos inside of the work folder.
    pub changed: usize,
    /// New files; a new folder counts once.
    pub untracked: usize,
    /// Repos that are none of its submodules, see [`WorkFolders::guard`].
    pub repos: Vec<NestedRepo>,
    /// As [`Guarded::is_done`](super::Guarded::is_done).
    pub is_guarded: bool,
    /// Folders that nobody could look into, so there may be more to say.
    pub unseen: Vec<PathBuf>,
    /// Commits here that the other side doesn't have. `None` if unknown.
    pub ahead: Option<usize>,
    /// Commits of the other side that are missing here.
    pub behind: Option<usize>,
    /// The newest of the last commit and the files that count above.
    pub last_change: Option<Timestamp>,
}

/// For [`WorkFolders::state`].
const MOST_TIME: Duration = Duration::from_secs(10);

impl WorkFolders {
    /// Compares with `other`: what [`Store::tip`](super::Store::tip) returns
    /// for the branch, or for its base if it was never pushed. This does not
    /// ask the remote. It is asked for often, so it gets ten seconds.
    pub async fn state(
        &self,
        folder: &WorkFolder,
        other: Option<&Commit>,
    ) -> Result<WorkState, GitError> {
        let state = timeout(MOST_TIME, self.look_at(folder, other)).await;
        state.unwrap_or(Err(GitError::TimedOut))
    }

    /// The newest commit of its branch. `None` if something else is checked out there.
    /// It costs little, so it can be asked every few seconds while an agent runs.
    pub async fn checked_out(&self, folder: &WorkFolder) -> Result<Option<Commit>, GitError> {
        self.check(folder).await?;
        let own = StandIn::of_folder(&self.store, &folder.path).await?;
        if !on_branch(&own, &folder.branch).await? {
            return Ok(None);
        }
        own_tip(&own, &folder.branch).await
    }

    async fn look_at(
        &self,
        folder: &WorkFolder,
        other: Option<&Commit>,
    ) -> Result<WorkState, GitError> {
        self.check(folder).await?;
        self.finish_import(folder).await?;
        let stand_in = StandIn::of_folder(&self.store, &folder.path).await?;
        let guarded = guard(folder, &stand_in, true).await?;
        let status = look(&folder.path, &stand_in).await?;
        let (ahead, behind) = match (&status.commit, other) {
            (Some(commit), Some(other)) => distance(&stand_in, commit, other).await?.unzip(),
            _ => (None, None),
        };
        let committed = match &status.commit {
            Some(commit) => commit_time(&stand_in, commit).await?,
            None => None,
        };
        let doing = match under_way(&folder.data()).await?.1 {
            None if self.read_half(&stand_in, folder).await?.is_some() => Some(Operation::Merge),
            doing => doing,
        };
        let (changed, untracked) = (status.changed.len(), status.untracked.len());
        let path = folder.path.clone();
        let files: Vec<PathBuf> = status.changed.into_iter().chain(status.untracked).collect();
        let edited = on_disk(move || Ok(newest(&path, &files))).await?;
        Ok(WorkState {
            head: status.head,
            commit: status.commit,
            doing,
            changed,
            untracked,
            repos: guarded.repos,
            is_guarded: guarded.is_done,
            unseen: guarded.unseen,
            ahead,
            behind,
            last_change: edited.max(committed),
        })
    }
}

/// Fails while something is going on in a Git folder.
pub(super) async fn check_idle(data: &Path) -> Result<(), GitError> {
    match under_way(data).await? {
        (true, _) => Err(Busy::GitRunning.into()),
        (false, Some(doing)) => Err(Busy::Doing(doing).into()),
        (false, None) => Ok(()),
    }
}

/// Whether Git is at work right now, and what it has begun.
async fn under_way(data: &Path) -> Result<(bool, Option<Operation>), GitError> {
    let path = data.to_path_buf();
    on_disk(move || {
        let data = Place::open(&path).map_err(|error| GitError::file(&path, &error))?;
        let mut signs = SIGNS.iter();
        let sign = signs.find(|(name, _)| data.has(Path::new(name)));
        let is_running = data.has(Path::new("index.lock"));
        Ok((is_running, sign.map(|(_, operation)| *operation)))
    })
    .await
}

/// The newest commit of the branch that the work folder is for. A branch that
/// is only another name for something else is refused.
pub(super) async fn own_tip(
    stand_in: &StandIn<'_>,
    branch: &str,
) -> Result<Option<Commit>, GitError> {
    let name = format!("refs/heads/{branch}");
    let format = "--format=%(objectname) %(refname) %(symref)";
    let call = stand_in.call(["for-each-ref", format, &name]);
    let answer = stand_in.ask(&call).await?;
    let answer = String::from_utf8_lossy(&answer);
    for line in answer.lines() {
        let mut parts = line.split(' ');
        let commit = parts.next().and_then(Commit::parse);
        if parts.next() == Some(&name) {
            return match parts.next() {
                None | Some("") => Ok(commit),
                Some(_) => Err(GitError::Symbolic(branch.to_string())),
            };
        }
    }
    Ok(None)
}

/// Whether the branch of the work folder is the one that is checked out.
pub(super) async fn on_branch(stand_in: &StandIn<'_>, branch: &str) -> Result<bool, GitError> {
    let call = stand_in.call(["symbolic-ref", "--quiet", "HEAD"]);
    let answer = stand_in.answer(&call).await?;
    Ok(answer.text == format!("refs/heads/{branch}\n").as_bytes())
}

/// Whether `new` is `old` or comes after it. `false` if one is not here.
pub(super) async fn leads_to(
    stand_in: &StandIn<'_>,
    old: &Commit,
    new: &Commit,
) -> Result<bool, GitError> {
    for commit in [old, new] {
        let call = stand_in.call(["cat-file", "-e", commit.as_str()]);
        if stand_in.answer(&call).await?.code != Some(0) {
            return Ok(false);
        }
    }
    let words = ["merge-base", "--is-ancestor", old.as_str(), new.as_str()];
    let answer = stand_in.answer(&stand_in.call(words)).await?;
    match answer.code {
        Some(0) => Ok(true),
        Some(1) => Ok(false),
        _ => Err(failure(&answer)),
    }
}

/// Everything in the work folder that is not committed.
pub(super) async fn look(folder: &Path, stand_in: &StandIn<'_>) -> Result<Status, GitError> {
    // Git doesn't go into submodules, where it would obey their settings.
    let words = [
        "status",
        "--porcelain=v2",
        "-z",
        "--branch",
        "--no-ahead-behind",
        "--no-renames",
        "--untracked-files=normal",
        "--ignored=matching",
        "--ignore-submodules=dirty",
    ];
    let call = stand_in.call(words).long();
    let (list, answer) = stand_in.answer_about_files(call).await?;
    // Git leaves out folders that it can't open, and is content.
    if answer.code != Some(0) || answer.errors.contains("could not open directory") {
        return Err(failure(&answer));
    }
    let mut status = on_disk(move || Status::parse(stream(&list)?)).await?;
    let index = index(stand_in).await?;
    let folder = folder.to_path_buf();
    let more = on_disk(move || {
        let place = Place::open(&folder).map_err(|error| GitError::file(&folder, &error))?;
        Ok(left_out(&place, index))
    });
    status.changed.extend(more.await?);
    Ok(status)
}

/// What `git status` doesn't mention, although it could be work.
fn left_out(place: &Place, index: Index) -> Vec<PathBuf> {
    // One that can't be read could have files.
    let is_filled = |path: &PathBuf| match place.below(path).and_then(|inside| inside.names()) {
        Ok(names) => !names.is_empty(),
        Err(_) => place.has(path),
    };
    let filled = index.submodules.into_iter().filter(is_filled);
    let own_repo = |path: &PathBuf| place.has(&path.join(".git"));
    let repos = index.folders.into_iter().filter(own_repo);
    index
        .hidden
        .into_iter()
        .chain(filled)
        .chain(repos)
        .collect()
}

fn newest(folder: &Path, files: &[PathBuf]) -> Option<Timestamp> {
    let place = Place::open(folder).ok()?;
    let changed = |file: &PathBuf| place.entry(file).ok()?.changed;
    files.iter().filter_map(changed).max()
}

/// How many commits only the first one has, and how many only the other one.
async fn distance(
    stand_in: &StandIn<'_>,
    commit: &Commit,
    other: &Commit,
) -> Result<Option<(usize, usize)>, GitError> {
    let range = format!("{commit}...{other}");
    let words = ["rev-list", "--left-right", "--count", &range, "--"];
    let call = stand_in.call(words);
    // Fails if the other commit is not here.
    let answer = stand_in.answer(&call).await?;
    let text = String::from_utf8_lossy(&answer.text);
    let counts = text.trim().split_once('\t');
    Ok(counts.and_then(|(left, right)| Some((left.parse().ok()?, right.parse().ok()?))))
}

async fn commit_time(
    stand_in: &StandIn<'_>,
    commit: &Commit,
) -> Result<Option<Timestamp>, GitError> {
    let words = [
        "rev-list",
        "--max-count=1",
        "--no-commit-header",
        "--format=%ct",
        commit.as_str(),
        "--",
    ];
    let call = stand_in.call(words);
    let answer = stand_in.ask(&call).await?;
    let seconds = String::from_utf8_lossy(&answer).trim().parse().ok();
    Ok(seconds.and_then(|seconds| Timestamp::from_second(seconds).ok()))
}
