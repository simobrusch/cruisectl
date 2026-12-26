//! Small things on the disk. The files of an agent are only for `walk`.

use std::ffi::OsStr;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufReader, Read};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Component, Path, PathBuf};

use rustix::fs::OFlags;

use super::error::GitError;
use crate::paths::create_private_dir;

const LONGEST_FILE: u64 = 64 * 1024;

/// `None` if there is no such file.
pub(super) fn read_small(path: &Path) -> Result<Option<Vec<u8>>, GitError> {
    match try_read(path) {
        Ok(text) => Ok(Some(text)),
        Err(error) if is_missing(&error) => Ok(None),
        Err(error) => Err(GitError::file(path, &error)),
    }
}

fn try_read(path: &Path) -> io::Result<Vec<u8>> {
    // A pipe in its place would let us wait forever.
    let flags = i32::try_from(OFlags::NONBLOCK.bits()).unwrap_or(0);
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(flags)
        .open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let mut text = Vec::new();
    file.take(LONGEST_FILE + 1).read_to_end(&mut text)?;
    if text.len() as u64 > LONGEST_FILE {
        return Err(io::ErrorKind::FileTooLarge.into());
    }
    Ok(text)
}

pub(super) fn is_missing(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
    )
}

/// The path in a file that holds nothing else, after `start`. A short one
/// begins at the folder of that file.
pub(super) fn path_in(file: &Path, start: &str) -> Result<Option<PathBuf>, GitError> {
    let Some(text) = read_small(file)? else {
        return Ok(None);
    };
    let Some(path) = text.strip_prefix(start.as_bytes()) else {
        return Ok(None);
    };
    let path = path.strip_suffix(b"\n").unwrap_or(path);
    let folder = file.parent().unwrap_or(file);
    Ok(Some(tidy(&folder.join(OsStr::from_bytes(path)))))
}

/// Resolves `..` by name only, since the folder may be gone.
fn tidy(path: &Path) -> PathBuf {
    let mut tidy = PathBuf::new();
    for part in path.components() {
        match part {
            Component::ParentDir => {
                tidy.pop();
            }
            Component::CurDir => {}
            part => tidy.push(part),
        }
    }
    tidy
}

/// Creates a folder that only the user can read, and returns its real path.
pub(super) fn private_folder(path: &Path) -> Result<PathBuf, GitError> {
    let created = create_private_dir(path).and_then(|()| path.canonicalize());
    created.map_err(|error| GitError::file(path, &error))
}

/// Puts a new file in the place of the old one in a single step.
pub(super) fn replace_bytes(file: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(folder) = file.parent() {
        fs::create_dir_all(folder)?;
    }
    let new = file.with_extension(format!("{}.new", uuid::Uuid::new_v4()));
    let written = fs::write(&new, bytes).and_then(|()| fs::rename(&new, file));
    if written.is_err() {
        let _ = fs::remove_file(&new);
    }
    written
}

pub(super) async fn rename(from: &Path, to: &Path) -> Result<(), GitError> {
    let (from, to) = (from.to_path_buf(), to.to_path_buf());
    on_disk(move || {
        if let Some(folder) = to.parent() {
            private_folder(folder)?;
        }
        fs::rename(&from, &to).map_err(|error| GitError::file(&from, &error))
    })
    .await
}

/// Runs calls to the disk where they hold up nothing else.
pub(super) async fn on_disk<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, GitError> + Send + 'static,
) -> Result<T, GitError> {
    #[cfg(test)]
    super::stops::here().await;
    let result = tokio::task::spawn_blocking(work).await;
    result.unwrap_or_else(|error| Err(GitError::Failed(error.to_string())))
}

/// Reads a file from the start, without having all of it in memory.
pub(super) fn stream(path: &Path) -> Result<BufReader<File>, GitError> {
    let file = File::open(path).map_err(|error| GitError::file(path, &error))?;
    Ok(BufReader::new(file))
}
