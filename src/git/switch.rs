//! Moves the branch and the index of a work folder to a new commit together.
//!
//! The index is finished next to the old one first. Our lock on it is a second
//! name for the finished file, so that it can be told from a lock of Git. As
//! long as the folder `JOURNAL` is there, a move is under way, and `recover`
//! finishes or undoes it, whenever the program was stopped.

use std::collections::{BTreeMap, HashSet};
use std::ffi::OsStr;
use std::fs;
use std::io::{self, ErrorKind};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use tokio::time::sleep;

use super::call::Call;
use super::deadline::Deadline;
use super::error::{Busy, GitError};
use super::files::{on_disk, read_small, rename, stream};
use super::import::{WAITING, drop_ref};
use super::nested::with_ends;
use super::program::failure;
use super::repo::Commit;
use super::stand_in::StandIn;
use super::state::{on_branch, own_tip};
use super::status::{lines, path, paths_in};
use super::submodules::{hide, read_index};
use super::walk::delete;
use super::work_folder::WorkFolder;

pub(super) const JOURNAL: &str = "import";
const LOCK_TIME: Duration = Duration::from_secs(5);
const LOCK_PAUSE: Duration = Duration::from_millis(100);
/// Which commit the finished index is for: the new one, or as before that of
/// another branch.
const BRANCH: &str = "branch";
const OTHER: &str = "other";
/// `git status` in a prompt can write the index at any time.
const TRIES: usize = 5;

pub(super) struct Switch<'a> {
    own: &'a StandIn<'a>,
    folder: &'a WorkFolder,
    old: Commit,
    new: Commit,
    /// The index is only for the branch if that is checked out.
    has_index: bool,
}

/// Fails without a change if the branch isn't at `old` any more.
pub(super) async fn switch(
    own: &StandIn<'_>,
    folder: &WorkFolder,
    old: &Commit,
    new: &Commit,
    deadline: &Deadline,
) -> Result<(), GitError> {
    for _ in 0..TRIES {
        let switch = Switch::prepare(own, folder, old, new);
        let switch = deadline.limit(switch).await?;
        // From here on it only takes a moment, and `recover` has to know of it.
        switch.begin().await?;
        let done = switch.run().await;
        if matches!(done, Ok(true)) || recover(own, folder).await? {
            return Ok(());
        }
        done?;
    }
    Err(Busy::GitRunning.into())
}

impl<'a> Switch<'a> {
    /// Builds the new index, but not in the work folder yet.
    pub async fn prepare(
        own: &'a StandIn<'a>,
        folder: &'a WorkFolder,
        old: &Commit,
        new: &Commit,
    ) -> Result<Self, GitError> {
        let switch = Self {
            own,
            folder,
            old: old.clone(),
            new: new.clone(),
            has_index: on_branch(own, &folder.branch).await?,
        };
        let aside = own.name(JOURNAL);
        let (from, to) = (folder.data().join("index"), aside.clone());
        let index = if switch.has_index { BRANCH } else { OTHER };
        let commits = format!("{old} {new} {index}\n");
        on_disk(move || {
            let copied = fs::create_dir(&to).and_then(|()| {
                fs::write(to.join("commits"), commits)?;
                fs::copy(&from, to.join("before"))?;
                fs::copy(&from, to.join("index")).map(drop)
            });
            copied.map_err(|error| GitError::file(&from, &error))
        })
        .await?;
        if switch.has_index {
            // The user may have staged something a moment ago.
            check_moved(own, [old, new], &aside.join("before")).await?;
            switch.build(&aside.join("index")).await?;
        }
        Ok(switch)
    }

    /// Notes what is about to happen.
    pub async fn begin(&self) -> Result<(), GitError> {
        let aside = self.own.name(JOURNAL);
        let journal = self.folder.data().join(JOURNAL);
        on_disk(move || {
            // Or a power cut could leave an index that is empty.
            let saved = ["commits", "index"]
                .iter()
                .try_for_each(|name| fs::File::open(aside.join(name))?.sync_all());
            saved.map_err(|error| GitError::file(&aside, &error))?;
            fs::rename(&aside, &journal).map_err(|error| GitError::file(&journal, &error))
        })
        .await
    }

    /// `false` if the index has changed since `begin`.
    async fn run(&self) -> Result<bool, GitError> {
        self.lock().await?;
        if !self.is_as_before().await? {
            return Ok(false);
        }
        self.move_branch().await?;
        if self.has_index && !is_checked_out(self.own, &self.new).await? {
            // The user was faster. `recover` does the rest.
            return Ok(false);
        }
        self.place_index().await?;
        end(self.own, self.folder, true).await?;
        Ok(true)
    }

    /// Sets an index to the new commit. The user's marks on files stay.
    async fn build(&self, index: &Path) -> Result<(), GitError> {
        let call = |words: &[&str]| self.own.words(words).with("GIT_INDEX_FILE", index);
        let whole = call(&["update-index", "--no-split-index"]);
        self.own.ask(&whole).await?;
        let is_marked = |_: &Path, mark: u8| mark == b'S' || mark.is_ascii_lowercase();
        let old = marks(self.own, index, is_marked).await?;
        let words = ["read-tree", "--reset", self.new.as_str()];
        self.own.ask(&call(&words)).await?;
        let names: HashSet<PathBuf> = old.keys().cloned().collect();
        let new = marks(self.own, index, move |file, _| names.contains(file)).await?;
        let marked = |is_marked: fn(&u8) -> bool| {
            let files = old.iter().filter(|(_, mark)| is_marked(mark));
            let files = files.filter(|(file, _)| new.contains_key(*file));
            files.map(|(file, _)| file.clone()).collect::<Vec<_>>()
        };
        for (how, files) in [
            (
                "--skip-worktree",
                marked(|mark| mark.eq_ignore_ascii_case(&b'S')),
            ),
            ("--assume-unchanged", marked(u8::is_ascii_lowercase)),
        ] {
            if !files.is_empty() {
                let input = self.own.list(&with_ends(&files))?;
                let words = ["update-index", how, "-z", "--stdin"];
                self.own.ask(&call(&words).input(input)).await?;
            }
        }
        let with_index = |call: Call| call.with("GIT_INDEX_FILE", index);
        let new = read_index(self.own, with_index).await?;
        hide(self.own, &new, with_index).await?;
        // Ends with 1 if files differ from the index, which is fine.
        let refresh = call(&["update-index", "-q", "--refresh"]).long();
        let answer = self.own.answer(&refresh).await?;
        if matches!(answer.code, Some(0 | 1)) {
            return Ok(());
        }
        Err(failure(&answer))
    }

    /// From here on, Git commands of the user that change the index wait.
    pub async fn lock(&self) -> Result<(), GitError> {
        let start = Instant::now();
        loop {
            if link_lock(&self.folder.data())? {
                return Ok(());
            }
            if start.elapsed() > LOCK_TIME {
                return Err(Busy::GitRunning.into());
            }
            sleep(LOCK_PAUSE).await;
        }
    }

    async fn is_as_before(&self) -> Result<bool, GitError> {
        let is_same = is_unchanged(&self.folder.data())?;
        Ok(is_same && on_branch(self.own, &self.folder.branch).await? == self.has_index)
    }

    pub async fn move_branch(&self) -> Result<(), GitError> {
        move_branch(self.own, self.folder, &self.old, &self.new).await
    }

    pub async fn place_index(&self) -> Result<(), GitError> {
        place(&self.folder.data()).await
    }
}

/// Fails if the branch is not at `old`.
async fn move_branch(
    own: &StandIn<'_>,
    folder: &WorkFolder,
    old: &Commit,
    new: &Commit,
) -> Result<(), GitError> {
    let name = format!("refs/heads/{}", folder.branch);
    let words = ["update-ref", "--no-deref", "-m", "cruisectl", &name];
    let call = own.call(words).path(new.as_str()).path(old.as_str());
    own.ask(&call).await.map(drop)
}

/// Ends a move that was cut off, and tells whether the branch has moved. Nobody
/// else may be at it, so the lock of the story has to be held.
pub(super) async fn recover(own: &StandIn<'_>, folder: &WorkFolder) -> Result<bool, GitError> {
    let data = folder.data();
    let journal = data.join(JOURNAL);
    if !journal.exists() {
        return Ok(false);
    }
    let commits = read_small(&journal.join("commits"))?.unwrap_or_default();
    let commits = String::from_utf8_lossy(&commits);
    let mut words = commits.split_whitespace();
    let (old, new) = (words.next(), words.next());
    let (old, new) = (old.and_then(Commit::parse), new.and_then(Commit::parse));
    let has_index = words.next() == Some(BRANCH);
    let mut has_moved = new.is_some() && own_tip(own, &folder.branch).await? == new;
    let is_locked = has_our("index.lock", &data);
    // Forward if possible: a Git command from before could still be running,
    // and move the branch in a moment.
    if !has_moved
        && is_locked
        && is_unchanged(&data)?
        && on_branch(own, &folder.branch).await? == has_index
        && let (Some(old), Some(new)) = (&old, &new)
    {
        has_moved = move_branch(own, folder, old, new).await.is_ok();
    }
    // The user may have gone to another branch since, in spite of the lock.
    let fits = match &new {
        Some(new) if has_index => is_checked_out(own, new).await?,
        _ => true,
    };
    if has_moved && fits && !is_locked && !has_our("index", &data) {
        // Someone deleted our lock. If they used Git since, the index is theirs.
        if is_unchanged(&data)? && !link_lock(&data)? {
            return Err(Busy::GitRunning.into());
        }
    }
    if has_moved && fits && has_our("index.lock", &data) {
        place(&data).await?;
    } else if is_locked {
        let lock = data.join("index.lock");
        fs::remove_file(&lock).map_err(|error| GitError::file(&lock, &error))?;
    }
    end(own, folder, has_moved).await?;
    Ok(has_moved)
}

async fn is_checked_out(own: &StandIn<'_>, commit: &Commit) -> Result<bool, GitError> {
    let call = own.call(["rev-parse", "--verify", "--quiet", "HEAD"]);
    let answer = own.answer(&call).await?;
    Ok(answer.text == format!("{commit}\n").as_bytes())
}

async fn end(own: &StandIn<'_>, folder: &WorkFolder, has_moved: bool) -> Result<(), GitError> {
    if has_moved {
        drop_ref(own, WAITING).await?;
    }
    let gone = own.name(&uuid::Uuid::new_v4().to_string());
    rename(&folder.data().join(JOURNAL), &gone).await?;
    on_disk(move || delete(&gone).map_err(|error| GitError::file(&gone, &error))).await
}

async fn place(data: &Path) -> Result<(), GitError> {
    rename(&data.join("index.lock"), &data.join("index")).await
}

/// `false` if there is a lock already.
fn link_lock(data: &Path) -> Result<bool, GitError> {
    let lock = data.join("index.lock");
    match fs::hard_link(data.join(JOURNAL).join("index"), &lock) {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == ErrorKind::AlreadyExists => Ok(false),
        Err(error) => Err(GitError::file(&lock, &error)),
    }
}

/// Whether this file is the finished index. A comparison of the content would
/// not do: a commit without changes has the same index as the one before.
fn has_our(name: &str, data: &Path) -> bool {
    let id = |path: &Path| fs::symlink_metadata(path).map(|file| (file.dev(), file.ino()));
    let ours = id(&data.join(JOURNAL).join("index"));
    ours.is_ok_and(|ours| id(&data.join(name)).is_ok_and(|file| file == ours))
}

fn is_unchanged(data: &Path) -> Result<bool, GitError> {
    let read =
        |path: PathBuf| fs::read(&path).map_err(|error: io::Error| GitError::file(path, &error));
    Ok(read(data.join("index"))? == read(data.join(JOURNAL).join("before"))?)
}

/// Fails if an index has anything that isn't in the commit.
pub(super) async fn check_staged(
    own: &StandIn<'_>,
    commit: &Commit,
    index: &Path,
) -> Result<(), GitError> {
    let words = [
        "diff-index",
        "--cached",
        "--name-only",
        "--no-renames",
        "-z",
    ];
    let call = own.call(words).path(commit.as_str()).path("--");
    let answer = own.ask(&call.with("GIT_INDEX_FILE", index)).await?;
    let staged: Vec<PathBuf> = paths_in(&answer).collect();
    if staged.is_empty() {
        return Ok(());
    }
    Err(GitError::Staged(staged))
}

/// Fails if an index has anything that is neither in the old commit nor in the
/// new one. What the new one has is not lost.
async fn check_moved(
    own: &StandIn<'_>,
    [old, new]: [&Commit; 2],
    index: &Path,
) -> Result<(), GitError> {
    let staged = match check_staged(own, old, index).await {
        Err(GitError::Staged(staged)) => staged,
        checked => return checked,
    };
    match check_staged(own, new, index).await {
        Err(GitError::Staged(other)) => {
            let lost = staged.into_iter().filter(|path| other.contains(path));
            let lost: Vec<PathBuf> = lost.collect();
            if lost.is_empty() {
                return Ok(());
            }
            Err(GitError::Staged(lost))
        }
        checked => checked,
    }
}

/// How Git marks these files: `S` if it skips one, and in lowercase if it takes
/// it as unchanged.
async fn marks(
    own: &StandIn<'_>,
    index: &Path,
    is_wanted: impl Fn(&Path, u8) -> bool + Send + 'static,
) -> Result<BTreeMap<PathBuf, u8>, GitError> {
    let call = own.call(["ls-files", "-z", "-v"]);
    let list = own.ask_about_files(call.with("GIT_INDEX_FILE", index));
    let list = list.await?;
    on_disk(move || {
        let mut found = BTreeMap::new();
        for line in lines(stream(&list)?) {
            if let [mark, b' ', file @ ..] = &line?[..]
                && is_wanted(Path::new(OsStr::from_bytes(file)), *mark)
            {
                found.insert(path(file), *mark);
            }
        }
        Ok(found)
    })
    .await
}
