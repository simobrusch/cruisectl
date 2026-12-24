//! Moves files into and out of a work folder without replacing any.
//!
//! As in `walk`, no link is followed. A folder that is missing is made, and one
//! that is empty after a file has left is deleted, as Git does it.

use std::ffi::OsStr;
use std::io::{self, ErrorKind};
use std::path::{Component, Path};

use rustix::fs::{AtFlags, Mode, linkat, mkdirat, renameat, unlinkat};
use rustix::io::Errno;

use super::walk::Place;

impl Place {
    /// The folder at this path below, which is made if there is nothing.
    pub fn make(&self, path: &Path) -> io::Result<Self> {
        let mut place = self.below(Path::new(""))?;
        for part in path.components() {
            let Component::Normal(name) = part else {
                return Err(ErrorKind::InvalidInput.into());
            };
            let mode = Mode::RWXU | Mode::RWXG | Mode::RWXO;
            match mkdirat(&place.0, name, mode) {
                Err(error) if error != Errno::EXIST => return Err(error.into()),
                _ => place = place.below(Path::new(name))?,
            }
        }
        Ok(place)
    }

    /// Moves a file from here to the same path in another place.
    pub fn take(&self, path: &Path, to: &Self) -> io::Result<()> {
        let (folder, name) = split(path)?;
        let to = to.make(folder)?;
        renameat(&self.below(folder)?.0, name, &to.0, name)?;
        Ok(())
    }

    /// Puts the file at the same path in another place here too. Fails with
    /// `AlreadyExists` if there is anything.
    pub fn give(&self, path: &Path, from: &Self) -> io::Result<()> {
        self.give_as(path, from, path)
    }

    /// The same for a file that is called `old` in the other place.
    pub fn give_as(&self, path: &Path, from: &Self, old: &Path) -> io::Result<()> {
        let ((folder, name), (old_folder, old)) = (split(path)?, split(old)?);
        let to = self.make(folder)?;
        let from = from.below(old_folder)?;
        linkat(&from.0, old, &to.0, name, AtFlags::empty())?;
        Ok(())
    }

    /// Deletes a file, and the folders above it that are empty then.
    pub fn drop_file(&self, path: &Path) -> io::Result<()> {
        let (folder, name) = split(path)?;
        unlinkat(&self.below(folder)?.0, name, AtFlags::empty())?;
        self.drop_empty(folder);
        Ok(())
    }

    /// Deletes this folder and those above it, as long as they are empty.
    pub fn drop_empty(&self, path: &Path) {
        for path in path.ancestors() {
            let Ok((folder, name)) = split(path) else {
                return;
            };
            let gone = self
                .below(folder)
                .and_then(|place| Ok(unlinkat(&place.0, name, AtFlags::REMOVEDIR)?));
            if gone.is_err() {
                return;
            }
        }
    }
}

fn split(path: &Path) -> io::Result<(&Path, &OsStr)> {
    let name = path.file_name().ok_or(ErrorKind::InvalidInput)?;
    Ok((path.parent().unwrap_or(Path::new("")), name))
}
