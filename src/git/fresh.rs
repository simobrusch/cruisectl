//! An index of our own, filled from commits and from the files of a work folder.
//! Nothing in the index of the user counts but the marks on files.

use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use uuid::Uuid;

use super::blobs::one_line;
use super::call::Call;
use super::differ::{Change, SUBMODULE, differ};
use super::error::GitError;
use super::nested::with_ends;
use super::program::failure;
use super::seen::{Seen, look_at};
use super::stand_in::StandIn;
use super::status::paths_in;
use super::tree::Tree;
use super::work_folder::WorkFolder;

/// What we write has to survive a power cut.
pub(super) const SAVED: [&str; 2] = ["-c", "core.fsync=committed,reference"];

/// Takes back whatever the files say. This place counts more than they do.
const NO_CHANGE: &str = "* !text !eol !crlf !ident !filter !working-tree-encoding\n";

/// The kind and the ID of each file that Git knows. The kind is that of Git.
pub(super) type Known = HashMap<PathBuf, (String, String)>;

/// An index that nobody else sees.
pub(super) struct Fresh<'a> {
    own: &'a StandIn<'a>,
    pub file: PathBuf,
    /// Where new content goes, if not into the work folder's Git folder.
    pub objects: Option<PathBuf>,
}

impl<'a> Fresh<'a> {
    /// `keeps` is false if the content of files is only needed for a look, or
    /// each one would leave all files behind.
    pub fn new(own: &'a StandIn<'a>, keeps: bool) -> Result<Self, GitError> {
        let objects = if keeps {
            None
        } else {
            let folder = own.name(&Uuid::new_v4().to_string());
            let line = [own.objects().as_os_str().as_bytes(), b"\n"].concat();
            let made = fs::create_dir_all(folder.join("info"))
                .and_then(|()| fs::write(folder.join("info/alternates"), line));
            made.map_err(|error| GitError::file(&folder, &error))?;
            Some(folder)
        };
        Ok(Self {
            own,
            file: own.name(&Uuid::new_v4().to_string()),
            objects,
        })
    }

    fn call(&self, words: &[&str]) -> Call {
        let words = match self.objects {
            Some(_) => words.to_vec(),
            None => [&SAVED[..], words].concat(),
        };
        let call = self.own.words(&words).with("GIT_INDEX_FILE", &self.file);
        match &self.objects {
            Some(objects) => call.with("GIT_OBJECT_DIRECTORY", objects),
            None => call,
        }
    }

    async fn ask_about(&self, words: &[&str], paths: &[PathBuf]) -> Result<Vec<u8>, GitError> {
        let list = self.own.list(&with_ends(paths))?;
        self.own.ask(&self.call(words).long().input(list)).await
    }

    pub async fn update(&self, how: &[&str], paths: &[PathBuf]) -> Result<(), GitError> {
        if paths.is_empty() {
            return Ok(());
        }
        let words = [&["update-index"], how, &["-z", "--stdin"]].concat();
        self.ask_about(&words, paths).await.map(drop)
    }

    /// Adds files as they are, byte for byte. Usually Git obeys attributes that
    /// come with the files, and may drop a part of what is in them.
    pub async fn add_as_they_are(&self, how: &[&str], paths: &[PathBuf]) -> Result<(), GitError> {
        let rules = self.own.name("info/attributes");
        let failed = |error| GitError::file(&rules, &error);
        fs::write(&rules, NO_CHANGE).map_err(failed)?;
        let updated = self.update(how, paths).await;
        fs::remove_file(&rules).map_err(failed)?;
        updated
    }

    /// Fills it with the files of the first one, and with those that only the
    /// others know.
    pub async fn fill(&self, bases: &[String]) -> Result<Known, GitError> {
        let mut bases = bases.iter();
        let Some(first) = bases.next() else {
            return Ok(Known::new());
        };
        self.own.ask(&self.call(&["read-tree", first])).await?;
        for base in bases {
            let more = differ(self.own, first, base, &["--diff-filter=A"]).await?;
            let lines: Vec<u8> = more.iter().flat_map(Change::for_index).collect();
            let words = ["update-index", "--replace", "-z", "--index-info"];
            let call = self.call(&words).input(self.own.list(&lines)?);
            self.own.ask(&call).await?;
        }
        self.known().await
    }

    /// What is in it now.
    pub async fn known(&self) -> Result<Known, GitError> {
        let list = self.call(&["ls-files", "-z", "--stage"]);
        let list = self.own.ask(&list).await?;
        Ok(list.split(|byte| *byte == 0).filter_map(entry).collect())
    }

    /// Submodules are never looked at. The user's marks on files stay, since
    /// Git would leave out such files too.
    pub async fn take_marks(&self, known: &Known) -> Result<Vec<PathBuf>, GitError> {
        let modules = known.iter().filter(|(_, (kind, _))| kind == SUBMODULE);
        let mut skipped: Vec<PathBuf> = modules.map(|(path, _)| path.clone()).collect();
        let list = self.own.call(["ls-files", "-z", "-v"]);
        let list = self.own.ask(&list).await?;
        let (mut assumed, mut hidden) = (Vec::new(), Vec::new());
        for line in list.split(|byte| *byte == 0) {
            let [mark, b' ', path @ ..] = line else {
                continue;
            };
            let path = PathBuf::from(OsStr::from_bytes(path));
            let is_file = known.get(&path).is_some_and(|(kind, _)| kind != SUBMODULE);
            let is_skipped = mark.eq_ignore_ascii_case(&b'S');
            if !is_file || !(is_skipped || mark.is_ascii_lowercase()) {
                continue;
            }
            hidden.push(path.clone());
            if is_skipped {
                skipped.push(path);
            } else {
                assumed.push(path);
            }
        }
        self.update(&["--skip-worktree"], &skipped).await?;
        self.update(&["--assume-unchanged"], &assumed).await?;
        Ok(hidden)
    }

    /// The files that Git knows and that are different now.
    pub async fn changed(
        &self,
        folder: &WorkFolder,
        known: &Known,
    ) -> Result<Vec<(PathBuf, Seen)>, GitError> {
        // Ends with 1 if some differ.
        let refresh = self.call(&["update-index", "-q", "--refresh"]).long();
        let answer = self.own.answer(&refresh).await?;
        if !matches!(answer.code, Some(0 | 1)) {
            return Err(failure(&answer));
        }
        let words = ["diff-files", "-z", "--name-only", "--ignore-submodules=all"];
        let list = self.own.ask(&self.call(&words).long()).await?;
        let mut changed = look_at(folder, paths_in(&list).collect()).await?;
        if let Some((path, _)) = changed.iter().find(|(_, seen)| *seen == Seen::Other) {
            return Err(GitError::NotAFile(path.clone()));
        }
        let same = self.same_bytes(folder, &changed, known).await?;
        self.update(&["--assume-unchanged"], &same).await?;
        let same: HashSet<PathBuf> = same.into_iter().collect();
        changed.retain(|(path, _)| !same.contains(path));
        Ok(changed)
    }

    /// Files that Git would save in another form, for example with other ends of
    /// lines, although they are exactly as in the commit. Nobody changed them.
    async fn same_bytes(
        &self,
        folder: &WorkFolder,
        changed: &[(PathBuf, Seen)],
        known: &Known,
    ) -> Result<Vec<PathBuf>, GitError> {
        let files = changed.iter().filter(|(path, seen)| {
            let is_same_kind = known.get(path).is_some_and(|(kind, _)| seen.is_kind(kind));
            is_same_kind && seen.is_file()
        });
        let files: Vec<PathBuf> = files.map(|(path, _)| path.clone()).collect();
        let ids = self.raw_ids(folder, &files).await?;
        let same = files.into_iter().zip(ids);
        let same = same.filter(|(path, id)| known[path].1 == *id);
        Ok(same.map(|(path, _)| path).collect())
    }

    /// The IDs that these files would have if Git saved them as they are.
    pub async fn raw_ids(
        &self,
        folder: &WorkFolder,
        files: &[PathBuf],
    ) -> Result<Vec<String>, GitError> {
        let files: Vec<PathBuf> = files.iter().map(|path| folder.path.join(path)).collect();
        raw_ids(self.own, &files).await
    }

    pub async fn tree(&self) -> Result<Tree, GitError> {
        let id = self.own.ask(&self.call(&["write-tree"]).long()).await?;
        let tree = Tree::parse(&one_line(&id));
        tree.ok_or_else(|| GitError::Failed("it gave no tree".to_string()))
    }

    /// The files that Git doesn't know and that nobody ignores.
    pub async fn others(&self) -> Result<Vec<PathBuf>, GitError> {
        let words = ["ls-files", "-z", "--others", "--exclude-standard"];
        let answer = self.own.answer(&self.call(&words).long()).await?;
        // Git leaves out folders that it can't open, and is content.
        if answer.code != Some(0) || answer.errors.contains("could not open directory") {
            return Err(failure(&answer));
        }
        Ok(paths_in(&answer.text).collect())
    }
}

/// The IDs that these files would have if Git saved them as they are. The paths
/// are whole ones.
pub(super) async fn raw_ids(own: &StandIn<'_>, files: &[PathBuf]) -> Result<Vec<String>, GitError> {
    if files.is_empty() {
        return Ok(Vec::new());
    }
    let lines: Vec<u8> = files.iter().flat_map(|path| quoted(path)).collect();
    let call = own.call(["hash-object", "--no-filters", "--stdin-paths"]);
    let ids = own.ask(&call.long().input(own.list(&lines)?)).await?;
    let ids = String::from_utf8_lossy(&ids);
    let ids: Vec<String> = ids.lines().map(str::to_string).collect();
    if ids.len() != files.len() {
        return Err(GitError::Failed("it left out some files".to_string()));
    }
    Ok(ids)
}

/// A line of its own for any path, also for one with a line break in it.
fn quoted(path: &Path) -> Vec<u8> {
    let bytes = path.as_os_str().as_bytes().iter();
    let inside = bytes.flat_map(|byte| match byte {
        b'"' | b'\\' | 0..=31 | 127.. => format!("\\{byte:03o}").into_bytes(),
        byte => vec![*byte],
    });
    let inside: Vec<u8> = inside.collect();
    [b"\"", inside.as_slice(), b"\"\n"].concat()
}

/// Reads `<mode> <id> <stage><tab><path>`.
fn entry(line: &[u8]) -> Option<(PathBuf, (String, String))> {
    let tab = line.iter().position(|byte| *byte == b'\t')?;
    let facts = String::from_utf8_lossy(&line[..tab]);
    let mut facts = facts.split(' ').map(str::to_string);
    let path = PathBuf::from(OsStr::from_bytes(&line[tab + 1..]));
    Some((path, (facts.next()?, facts.next()?)))
}
