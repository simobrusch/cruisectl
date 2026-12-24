//! Repos that an agent leaves in the files of a work folder.
//!
//! `git add -A` makes a submodule of such a repo, and from then on `git status`
//! runs what its settings name. So the user's Git is told to ignore them. That
//! only helps with the repos that are there when it is done: while an agent
//! runs, it can make another one at any time.

use std::collections::HashSet;
use std::ffi::OsString;
use std::fs;
use std::io::{self, ErrorKind};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use rustix::fs::FileType;

use super::call::Call;
use super::error::GitError;
use super::files::{on_disk, path_in, replace_bytes};
use super::program::failure;
use super::stand_in::StandIn;
use super::status::Index;
use super::submodules::{hide, index};
use super::walk::{Place, Unseen};
use super::work_folder::{WorkFolder, WorkFolders};

const READ_BY_GIT: [&str; 3] = [".gitattributes", ".gitignore", ".gitmodules"];
const BEGIN: &[u8] = b"# cruisectl: other repos in this folder. This part is written anew.\n";
const END: &[u8] = b"# cruisectl: end\n";

/// A repo in a work folder that is none of its submodules.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NestedRepo {
    /// Its Git folder, or the file that leads there.
    pub path: PathBuf,
    /// `git add -A` would make a submodule of it, since a `.gitignore` says
    /// that it must not be ignored, or since it is in the place of a file that
    /// Git knows. For such a file `git commit -a` is enough. After that,
    /// `git status` and others run what its settings name. In the place of a
    /// submodule, `git submodule` goes in at once. Tell the user before a shell
    /// opens.
    pub is_open: bool,
}

/// What [`WorkFolders::guard`] found and did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Guarded {
    pub repos: Vec<NestedRepo>,
    /// Folders that nobody could look into. Git ignores those that are too deep.
    pub unseen: Vec<PathBuf>,
    /// A Git command of the user was at work, so not every submodule has its
    /// mark yet. Call it again soon.
    pub is_done: bool,
}

impl WorkFolders {
    /// Keeps the user's Git away from submodules and from repos that an agent
    /// has made, and names those. Whoever uses Git inside such a repo still
    /// runs what its settings name.
    ///
    /// To be called every few seconds while an agent runs, at once when it has
    /// ended, and before a shell opens in the work folder. It waits for nobody.
    pub async fn guard(&self, folder: &WorkFolder) -> Result<Guarded, GitError> {
        self.check(folder).await?;
        let own = StandIn::of_folder(&self.store, &folder.path).await?;
        guard(folder, &own, true).await
    }
}

/// With `is_hasty`, it leaves the marks for later if the index is locked.
pub(super) async fn guard(
    folder: &WorkFolder,
    own: &StandIn<'_>,
    is_hasty: bool,
) -> Result<Guarded, GitError> {
    let index = index(own).await?;
    let how = |call: Call| if is_hasty { call.hasty() } else { call };
    let is_done = match hide(own, &index, how).await {
        Err(GitError::InUse(_)) if is_hasty => false,
        hidden => hidden.map(|()| true)?,
    };
    let path = folder.path.clone();
    let (inside, new, replaced) = on_disk(move || {
        let found = Place::open(&path).and_then(|place| look(&path, &place, &index));
        let (inside, new) = found.map_err(|error| GitError::file(&path, &error))?;
        let list = [&new[..], &inside.unseen.too_deep].concat();
        write_block(&path.join(".git/info/exclude"), &list)?;
        // No list counts for a path that Git knows.
        let replaced = [index.known(&new)?, index.submodules].concat();
        Ok((inside, new, replaced))
    })
    .await?;
    if let Some(file) = inside.no_files.first() {
        return Err(GitError::NotAFile(file.clone()));
    }
    let mut open = not_ignored(own, new).await?;
    open.extend(replaced);
    let is_open = |path: &Path| {
        // One without a folder `.git` is named itself.
        let folder = if is_git(path) {
            path.parent()
        } else {
            Some(path)
        };
        folder.is_some_and(|folder| open.contains(folder))
    };
    let repos = inside.repos.into_iter().map(|path| NestedRepo {
        is_open: is_open(&path),
        path,
    });
    Ok(Guarded {
        repos: repos.collect(),
        unseen: [inside.unseen.closed, inside.unseen.too_deep].concat(),
        is_done,
    })
}

/// The folders of all repos that are no submodules, also where Git ignores them.
pub(super) fn other_repos(
    folder: &Path,
    place: &Place,
    submodules: &[PathBuf],
) -> io::Result<Vec<PathBuf>> {
    let repos = repos_in(place)?.repos.into_iter();
    let repos = repos.filter(|repo| !is_submodule(folder, place, repo, submodules));
    let folders = repos.map(|repo| match repo.parent() {
        Some(parent) if is_git(&repo) => parent.to_path_buf(),
        _ => repo,
    });
    Ok(folders.collect())
}

/// The repos that are no submodules, and which folders of them Git would take
/// for new submodules.
fn look(folder: &Path, place: &Place, index: &Index) -> io::Result<(Inside, Vec<PathBuf>)> {
    let mut inside = repos_in(place)?;
    let repos = &mut inside.repos;
    repos.retain(|repo| !is_submodule(folder, place, repo, &index.submodules));
    repos.sort();
    // Git never makes one of a folder in which it knows files, and it takes a
    // bare repo for plain files. To ignore those would hide work.
    let is_new = |parent: &Path| {
        !index.folders.contains(parent) && !index.submodules.iter().any(|path| path == parent)
    };
    let new = repos.iter().filter(|repo| is_git(repo));
    let new = new.filter_map(|repo| repo.parent());
    let new = new.filter(|parent| is_new(parent));
    let new = new.map(Path::to_path_buf).collect();
    Ok((inside, new))
}

/// Which of these folders Git doesn't ignore all the same. A `.gitignore`
/// counts more than our list.
async fn not_ignored(
    own: &StandIn<'_>,
    folders: Vec<PathBuf>,
) -> Result<HashSet<PathBuf>, GitError> {
    if folders.is_empty() {
        return Ok(HashSet::new());
    }
    let list = own.list(&with_ends(&folders))?;
    let call = own.call(["check-ignore", "--no-index", "-z", "--stdin"]);
    let answer = own.answer(&call.input(list)).await?;
    // Ends with 1 if none is ignored.
    if !matches!(answer.code, Some(0 | 1)) {
        return Err(failure(&answer));
    }
    let ignored: HashSet<&[u8]> = answer.text.split(|byte| *byte == 0).collect();
    let folders = folders.into_iter();
    let open = folders.filter(|folder| !ignored.contains(folder.as_os_str().as_bytes()));
    Ok(open.collect())
}

/// Each path with a zero after it.
pub(super) fn with_ends(paths: &[PathBuf]) -> Vec<u8> {
    let parts = paths
        .iter()
        .flat_map(|path| [path.as_os_str().as_bytes(), b"\0"]);
    parts.collect::<Vec<_>>().concat()
}

/// Puts our part at the end of the list, where nothing of the user comes after
/// it. The rest stays as it is.
fn write_block(file: &Path, folders: &[PathBuf]) -> Result<(), GitError> {
    let failed = |error: &io::Error| GitError::file(file, error);
    let old = match fs::read(file) {
        Err(error) if error.kind() == ErrorKind::NotFound => Vec::new(),
        old => old.map_err(|error| failed(&error))?,
    };
    let mut new = without_block(&old);
    if !folders.is_empty() {
        if !new.is_empty() && !new.ends_with(b"\n") {
            new.push(b'\n');
        }
        new.extend_from_slice(BEGIN);
        new.extend(folders.iter().flat_map(|folder| pattern(folder)));
        new.extend_from_slice(END);
    }
    if new == old {
        return Ok(());
    }
    replace_bytes(file, &new).map_err(|error| failed(&error))
}

fn without_block(text: &[u8]) -> Vec<u8> {
    let mut is_ours = false;
    let lines = text.split_inclusive(|byte| *byte == b'\n');
    let kept = lines.filter(|line| {
        is_ours |= *line == BEGIN;
        let keep = !is_ours;
        is_ours &= *line != END;
        keep
    });
    kept.collect::<Vec<_>>().concat()
}

/// A line that stands for exactly this folder.
fn pattern(folder: &Path) -> Vec<u8> {
    let mut line = b"/".to_vec();
    for byte in folder.as_os_str().as_bytes() {
        match byte {
            // A list can't name it, but this stands for any single character.
            b'\n' => line.push(b'?'),
            b'\\' | b'*' | b'?' | b'[' => line.extend([b'\\', *byte]),
            _ => line.push(*byte),
        }
    }
    line.extend(b"/\n");
    line
}

/// Only if its Git data is where Git puts it, out of reach for agents.
fn is_submodule(folder: &Path, place: &Place, repo: &Path, submodules: &[PathBuf]) -> bool {
    let is_known = |parent: &Path| submodules.iter().any(|path| path == parent);
    let is_file = place.entry(repo).is_ok_and(|entry| entry.is_file);
    let modules = folder.join(".git/modules");
    let leads_there = || {
        let data = path_in(&folder.join(repo), "gitdir: ").ok().flatten();
        let data = data.and_then(|data| data.canonicalize().ok());
        data.is_some_and(|data| data.starts_with(modules))
    };
    repo.parent().is_some_and(is_known) && is_file && leads_there()
}

/// What a look at all folders found.
pub(super) struct Inside {
    /// All repos in the work folder but its own, also those without a file
    /// that Git would show.
    pub repos: Vec<PathBuf>,
    /// Git waits forever for what comes out of these.
    no_files: Vec<PathBuf>,
    pub unseen: Unseen,
}

pub(super) fn repos_in(place: &Place) -> io::Result<Inside> {
    let (mut repos, mut no_files) = (Vec::new(), Vec::new());
    let unseen = place.walk_folders(&mut |path, inside| {
        if path == Path::new(".git") {
            return false;
        }
        let is_root = path == Path::new("");
        for (name, kind) in inside {
            // Some systems don't tell capital letters from small ones.
            if !is_root && name.eq_ignore_ascii_case(".git") {
                repos.push(path.join(name));
            }
            let is_file = kind.is_file() || kind.is_dir() || kind.is_symlink();
            if !is_file && READ_BY_GIT.iter().any(|known| name == known) {
                no_files.push(path.join(name));
            }
        }
        if !is_root && !is_git(path) && looks_bare(inside) {
            repos.push(path.to_path_buf());
        }
        // Git takes a bare repo for plain files, and goes on in there.
        !is_git(path)
    })?;
    Ok(Inside {
        repos,
        no_files,
        unseen,
    })
}

/// What Git itself goes by. The objects can also be elsewhere.
fn looks_bare(inside: &[(OsString, FileType)]) -> bool {
    let has = |name: &str| {
        inside
            .iter()
            .any(|(known, _)| known.eq_ignore_ascii_case(name))
    };
    has("HEAD") && (has("commondir") || (has("objects") && has("refs")))
}

fn is_git(path: &Path) -> bool {
    let name = path.file_name();
    name.is_some_and(|name| name.eq_ignore_ascii_case(".git"))
}
