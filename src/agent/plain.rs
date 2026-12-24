//! Reads files that an agent may have put in the place of ours.

use std::fs::{File, OpenOptions};
use std::io::{self, ErrorKind, Read};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

use rustix::fs::OFlags;

/// Far more than any file of a login has, in bytes. An agent could leave one
/// that fills the memory.
const MOST: u64 = 16 * 1024 * 1024;

/// Opens it only if it is a file. It follows no link and waits for no pipe.
pub(super) fn open(path: &Path) -> io::Result<File> {
    let flags = OFlags::NOFOLLOW | OFlags::NONBLOCK;
    let flags = i32::try_from(flags.bits()).map_err(io::Error::other)?;
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(flags)
        .open(path)?;
    if file.metadata()?.is_file() {
        Ok(file)
    } else {
        Err(ErrorKind::InvalidInput.into())
    }
}

pub(super) fn read(path: &Path) -> io::Result<Vec<u8>> {
    let mut text = Vec::new();
    open(path)?.take(MOST + 1).read_to_end(&mut text)?;
    if u64::try_from(text.len()).is_ok_and(|length| length <= MOST) {
        Ok(text)
    } else {
        Err(ErrorKind::FileTooLarge.into())
    }
}

/// Not through a link.
pub(super) fn is_file_with_text(path: &Path) -> bool {
    let data = path.symlink_metadata();
    data.is_ok_and(|data| data.is_file() && data.len() > 0)
}
