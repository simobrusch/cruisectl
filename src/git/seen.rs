//! What is in the place of a file, without following a link.

use std::path::{Path, PathBuf};

use super::blobs::sizes_of;
use super::error::GitError;
use super::files::on_disk;
use super::fresh::Known;
use super::private::is_private;
use super::refused::Refused;
use super::stand_in::StandIn;
use super::walk::Place;
use super::work_folder::WorkFolder;

const MB: u64 = 1024 * 1024;
/// GitHub takes no bigger ones, and Git would read all of it.
const LARGEST: u64 = 100 * MB;
const TOGETHER: u64 = 1024 * MB;
/// Keys are short, and begin with a line that says so.
const START: usize = 64 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Seen {
    /// Nothing, or a folder.
    Gone,
    /// A file or a link.
    File {
        size: u64,
        is_link: bool,
        is_program: bool,
        is_private: bool,
    },
    /// Such as a pipe.
    Other,
}

impl Seen {
    pub fn size(self) -> Option<u64> {
        match self {
            Self::File { size, .. } => Some(size),
            _ => None,
        }
    }

    pub fn is_private(self) -> bool {
        matches!(self, Self::File { is_private, .. } if is_private)
    }

    /// No link, and nothing else that has no content of its own.
    pub fn is_file(self) -> bool {
        matches!(self, Self::File { is_link: false, .. })
    }

    /// Whether Git would call this kind of file so.
    pub fn is_kind(self, kind: &str) -> bool {
        match self {
            Self::File { is_link: true, .. } => kind == "120000",
            Self::File { is_program, .. } => kind == if is_program { "100755" } else { "100644" },
            _ => false,
        }
    }
}

/// Looks at these files one by one.
pub(super) async fn look_at(
    folder: &WorkFolder,
    paths: Vec<PathBuf>,
) -> Result<Vec<(PathBuf, Seen)>, GitError> {
    let root = folder.path.clone();
    on_disk(move || {
        let place = Place::open(&root).map_err(|error| GitError::file(&root, &error))?;
        let seen = paths.into_iter().map(|path| {
            let seen = see(&place, &path);
            let seen = seen.map_err(|error| GitError::file(root.join(&path), &error))?;
            Ok((path, seen))
        });
        seen.collect()
    })
    .await
}

fn see(place: &Place, path: &Path) -> std::io::Result<Seen> {
    if !place.has(path) {
        return Ok(Seen::Gone);
    }
    let entry = place.entry(path)?;
    if entry.is_folder {
        return Ok(Seen::Gone);
    }
    if !entry.is_file && !entry.is_link {
        return Ok(Seen::Other);
    }
    let start = if entry.is_file {
        place.start_of(path, START)
    } else {
        Ok(Vec::new())
    };
    Ok(Seen::File {
        size: entry.size,
        is_link: entry.is_link,
        is_program: entry.is_program(),
        // Git will say that it can't read it.
        is_private: is_private(path, &start.unwrap_or_default()),
    })
}

/// Fails if one of them is so big that Git should not even read it, unless Git
/// has one of this size there already.
pub(super) async fn check_sizes(
    own: &StandIn<'_>,
    folder: &WorkFolder,
    known: &Known,
) -> Result<(), GitError> {
    let (root, paths) = (folder.path.clone(), known.keys().cloned());
    let paths: Vec<PathBuf> = paths.collect();
    let big = on_disk(move || {
        let big = paths.into_iter().filter_map(|path| {
            let file = std::fs::symlink_metadata(root.join(&path)).ok()?;
            let is_big = file.is_file() && file.len() > LARGEST;
            is_big.then_some((path, file.len()))
        });
        Ok(big.collect::<Vec<_>>())
    });
    let big = big.await?;
    let ids: Vec<String> = big.iter().map(|(path, _)| known[path].1.clone()).collect();
    let before = sizes_of(own, &ids).await?;
    let mut both = big.into_iter().zip(before);
    match both.find(|((_, now), before)| *before != Some(*now)) {
        Some(((path, _), _)) => Err(Refused::FileTooBig(path).into()),
        None => Ok(()),
    }
}

pub(super) fn check_together(files: &[(PathBuf, u64)]) -> Result<(), GitError> {
    if let Some((path, _)) = files.iter().find(|(_, size)| *size > LARGEST) {
        return Err(Refused::FileTooBig(path.clone()).into());
    }
    let together = files
        .iter()
        .fold(0, |all: u64, (_, x)| all.saturating_add(*x));
    if together > TOGETHER {
        return Err(Refused::TooMuch.into());
    }
    Ok(())
}
