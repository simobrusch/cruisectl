//! Reads what `git status` and `git ls-files` say about a work folder.

use std::collections::{BTreeSet, HashSet};
use std::ffi::OsStr;
use std::io::BufRead;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use super::error::GitError;
use super::files::stream;
use super::repo::Commit;

/// What a work folder has checked out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Head {
    Branch(String),
    /// A commit without a branch.
    Detached,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Status {
    pub head: Head,
    /// `None` before the first commit of a branch.
    pub commit: Option<Commit>,
    pub changed: BTreeSet<PathBuf>,
    pub untracked: Vec<PathBuf>,
    pub ignored: Vec<PathBuf>,
}

impl Status {
    /// Reads version 2 of the format, with `-z` and without renames.
    pub fn parse(text: impl BufRead) -> Result<Self, GitError> {
        let mut status = Self {
            head: Head::Detached,
            commit: None,
            changed: BTreeSet::new(),
            untracked: Vec::new(),
            ignored: Vec::new(),
        };
        for line in lines(text) {
            let line = line?;
            let (kind, rest) = split_at_space(&line);
            match kind {
                b"#" => status.header(rest),
                b"1" => status.changed.extend(path_after(rest, 7)),
                b"u" => status.changed.extend(path_after(rest, 9)),
                b"?" => status.untracked.push(path(rest)),
                b"!" => status.ignored.push(path(rest)),
                _ => return Err(unknown()),
            }
        }
        Ok(status)
    }

    fn header(&mut self, line: &[u8]) {
        let (name, value) = split_at_space(line);
        let value = String::from_utf8_lossy(value);
        match name {
            b"branch.oid" => self.commit = Commit::parse(&value),
            b"branch.head" if value != "(detached)" => {
                self.head = Head::Branch(value.into_owned());
            }
            _ => {}
        }
    }
}

/// What `git status` leaves out.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Index {
    /// Files that Git was told not to look at.
    pub hidden: Vec<PathBuf>,
    pub submodules: Vec<PathBuf>,
    /// Those of them that Git goes into.
    pub shown: Vec<PathBuf>,
    /// All folders with files that Git knows.
    pub folders: BTreeSet<PathBuf>,
    /// The answer of Git, for [`Index::known`].
    pub list: PathBuf,
}

impl Index {
    /// Reads the output of `git ls-files -z -v --stage`.
    pub fn parse(text: impl BufRead) -> Result<Self, GitError> {
        let mut index = Self::default();
        for line in lines(text) {
            let line = line?;
            let (facts, file) = facts_and_path(&line)?;
            let (tag, mode) = split_at_space(facts);
            let is_submodule = mode.starts_with(b"160000 ");
            let is_hidden = tag == b"S" || tag.iter().any(u8::is_ascii_lowercase);
            // We hide submodules, and look at them in another way.
            if is_hidden && !is_submodule {
                index.hidden.push(file.clone());
            }
            let folders = file.ancestors().skip(1);
            for folder in folders.filter(|folder| *folder != Path::new("")) {
                if !index.folders.insert(folder.to_path_buf()) {
                    break;
                }
            }
            if is_submodule {
                if !tag.eq_ignore_ascii_case(b"S") {
                    index.shown.push(file.clone());
                }
                index.submodules.push(file);
            }
        }
        Ok(index)
    }

    /// Those of these paths that Git knows as a file. All of its files would
    /// take a lot of memory.
    pub fn known(&self, wanted: &[PathBuf]) -> Result<Vec<PathBuf>, GitError> {
        let mut known = Vec::new();
        if wanted.is_empty() {
            return Ok(known);
        }
        let mut wanted: HashSet<&PathBuf> = wanted.iter().collect();
        for line in lines(stream(&self.list)?) {
            let line = line?;
            let (_, file) = facts_and_path(&line)?;
            if wanted.remove(&file) {
                known.push(file);
            }
        }
        Ok(known)
    }
}

/// The parts of an answer that has a zero after each.
pub(super) fn lines(text: impl BufRead) -> impl Iterator<Item = Result<Vec<u8>, GitError>> {
    let failed = |error: std::io::Error| GitError::Failed(error.kind().to_string());
    text.split(0).map(move |line| line.map_err(failed))
}

/// Reads a list of paths with a zero after each.
pub(super) fn paths_in(text: &[u8]) -> impl Iterator<Item = PathBuf> {
    let lines = text.split(|byte| *byte == 0);
    lines.filter(|line| !line.is_empty()).map(path)
}

fn facts_and_path(line: &[u8]) -> Result<(&[u8], PathBuf), GitError> {
    let tab = line.iter().position(|byte| *byte == b'\t');
    let (facts, file) = line.split_at(tab.ok_or_else(unknown)?);
    Ok((facts, path(&file[1..])))
}

fn split_at_space(line: &[u8]) -> (&[u8], &[u8]) {
    match line.iter().position(|byte| *byte == b' ') {
        Some(at) => (&line[..at], &line[at + 1..]),
        None => (line, b""),
    }
}

pub(super) fn path(bytes: &[u8]) -> PathBuf {
    PathBuf::from(OsStr::from_bytes(bytes))
}

/// The path that follows this many words. It can have spaces itself.
fn path_after(line: &[u8], words: usize) -> Option<PathBuf> {
    let last = line.splitn(words + 1, |byte| *byte == b' ').nth(words);
    last.map(path)
}

fn unknown() -> GitError {
    GitError::Failed("its answer makes no sense".to_string())
}
