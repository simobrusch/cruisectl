//! Shows a sandbox that is just being set up whether this process still lives.
//!
//! `bwrap --die-with-parent` ends everything with this process, but the first
//! program in the sandbox asks for that only once all is in place. If this process
//! were killed before, an agent would start that nobody watches.
//!
//! So there is a pipe that nobody ever writes to. Only this process can, and it
//! never closes that end. The sandbox looks at the other end last: if it is
//! closed, nothing starts.

use std::io::{self, PipeReader, PipeWriter, pipe};
use std::os::fd::AsRawFd;
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};

static LINE: Mutex<Option<(PipeReader, PipeWriter)>> = Mutex::new(None);

/// Where a program that this one starts can open the end to look at. No program
/// inherits any of the two.
pub(super) fn path() -> io::Result<PathBuf> {
    let mut line = LINE.lock().unwrap_or_else(PoisonError::into_inner);
    let ends = match line.take() {
        Some(ends) => ends,
        None => pipe()?,
    };
    let number = ends.0.as_raw_fd();
    *line = Some(ends);
    Ok(format!("/proc/{}/fd/{number}", std::process::id()).into())
}
