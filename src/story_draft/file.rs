//! Reads a template file that the user named in the settings.

use std::fmt;
use std::fs::File;
use std::io::{self, Read};
use std::os::fd::OwnedFd;
use std::path::{Path, PathBuf};

use rustix::fs::{Mode, OFlags};
use thiserror::Error;

use crate::clean::{clean, clean_lines};
use crate::config::{Config, RepoConfig, work_type_key};

/// In bytes. Jira takes even less for a description.
const LARGEST: u64 = 64 * 1024;
/// Doesn't wait for the other end of a pipe.
const IN_FILE: OFlags = OFlags::NONBLOCK
    .union(OFlags::NOCTTY)
    .union(OFlags::CLOEXEC);

/// A file from the settings. It may not exist.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TemplateFile {
    /// A relative path must lead to a file inside of `repo`.
    pub path: PathBuf,
    pub repo: PathBuf,
}

/// What is wrong with a template file. It never stops the user from writing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TemplateProblem {
    pub path: PathBuf,
    /// Where in the file, counted from 1. `None` if the file is not used at all.
    pub line: Option<usize>,
    pub reason: String,
    /// Whether it affects what is sent below that line.
    pub serious: bool,
}

/// One line that is safe to show.
impl fmt::Display for TemplateProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let path = self.path.display();
        let text = match self.line {
            Some(line) => format!("The template {path} has a mistake in line {line}: "),
            None => format!("The template {path} is not used: "),
        };
        write!(f, "{}{}", clean(&text), clean(&self.reason))
    }
}

#[derive(Debug, Error)]
pub(super) enum FileError {
    #[error("There is no such file.")]
    Missing,
    #[error("It is outside of the repo. Only a path that starts with / or ~/ may lead there.")]
    Outside,
    #[error("It is not a normal file.")]
    NotAFile,
    #[error("It is larger than 64 kB.")]
    TooLarge,
    #[error("It is not UTF-8 text.")]
    NotText,
    #[error("Could not read it: {0}.")]
    Io(io::Error),
}

impl From<io::Error> for FileError {
    fn from(error: io::Error) -> Self {
        match error.kind() {
            io::ErrorKind::NotFound => Self::Missing,
            _ => Self::Io(error),
        }
    }
}

impl TemplateFile {
    /// The file that the settings name for a work type of a Jira project. If
    /// several repos belong to the project, the first one with such a file.
    pub fn find(config: &Config, project: &str, kind: &str) -> Option<Self> {
        let kind = work_type_key(kind);
        let of_project = |repo: &&RepoConfig| repo.jira_projects.iter().any(|key| key == project);
        let mut repos = config.repos.iter().filter(of_project);
        repos.find_map(|repo| {
            Some(Self {
                path: repo.templates.get(&kind)?.clone(),
                repo: repo.path.clone(),
            })
        })
    }

    /// Where it should be.
    pub(super) fn full_path(&self) -> PathBuf {
        self.repo.join(&self.path)
    }

    /// Reads the file. Blocks, but not for longer than the disk takes: a pipe
    /// or a device is refused.
    pub(super) fn read(&self) -> Result<String, FileError> {
        if self.path.is_absolute() {
            return read_text(open(&self.path)?);
        }
        let root = self.repo.canonicalize()?;
        let real = self.full_path().canonicalize()?;
        let inner = real.strip_prefix(&root).map_err(|_| FileError::Outside)?;
        if !real.is_file() {
            return Err(FileError::NotAFile);
        }
        read_text(open_beneath(&root, inner)?)
    }
}

/// Opens a normal file. Anything else is refused without waiting for it.
fn open(path: &Path) -> Result<File, FileError> {
    // Only to open a device can already do something.
    if !path.metadata()?.is_file() {
        return Err(FileError::NotAFile);
    }
    normal(rustix::fs::open(path, IN_FILE, Mode::empty()))
}

/// Opens a normal file of ours. A link in its place is refused.
pub(super) fn open_unlinked(path: &Path) -> Result<File, FileError> {
    if !path.symlink_metadata()?.is_file() {
        return Err(FileError::NotAFile);
    }
    let flags = IN_FILE | OFlags::NOFOLLOW;
    normal(rustix::fs::open(path, flags, Mode::empty()))
}

/// Opens a path below `root` and follows no link on the way, so the file is
/// inside even if someone swaps a folder for a link meanwhile.
fn open_beneath(root: &Path, inner: &Path) -> Result<File, FileError> {
    let (Some(folders), Some(name)) = (inner.parent(), inner.file_name()) else {
        return Err(FileError::NotAFile);
    };
    let in_folder = OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    let start = rustix::fs::open(root, in_folder, Mode::empty()).map_err(io::Error::from)?;
    let folder = folders.iter().try_fold(start, |folder, name| {
        rustix::fs::openat(folder, name, in_folder, Mode::empty()).map_err(io::Error::from)
    })?;
    normal(rustix::fs::openat(
        folder,
        name,
        IN_FILE | OFlags::NOFOLLOW,
        Mode::empty(),
    ))
}

/// Checks the file that was opened, which is not always what the path was before.
fn normal(opened: rustix::io::Result<OwnedFd>) -> Result<File, FileError> {
    let file = File::from(opened.map_err(io::Error::from)?);
    if file.metadata()?.is_file() {
        Ok(file)
    } else {
        Err(FileError::NotAFile)
    }
}

fn read_text(file: File) -> Result<String, FileError> {
    let mut bytes = Vec::new();
    file.take(LARGEST + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > LARGEST {
        return Err(FileError::TooLarge);
    }
    let text = String::from_utf8(bytes).map_err(|_| FileError::NotText)?;
    Ok(tidy(&text))
}

/// Text from outside with the line ends of Unix and without hidden characters.
/// Tabs stay, for code.
pub(super) fn tidy(text: &str) -> String {
    let text = text.replace("\r\n", "\n");
    let parts: Vec<_> = text.split('\t').map(clean_lines).collect();
    parts.join("\t")
}

#[cfg(test)]
#[path = "file_tests.rs"]
mod tests;
