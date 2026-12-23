//! Locks between commands of ours, also those of another process.
//!
//! The system drops such a lock when its process ends, however it ends.

use std::fs::{File, OpenOptions, TryLockError};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use tokio::time::sleep;

use super::error::GitError;

const PAUSE: Duration = Duration::from_millis(50);

/// Held until the last copy is gone.
#[derive(Debug)]
pub(super) struct Lock {
    _file: File,
}

impl Lock {
    pub async fn wait(path: PathBuf, patience: Duration) -> Result<Arc<Self>, GitError> {
        let start = Instant::now();
        loop {
            if let Some(lock) = Self::try_take(&path)? {
                return Ok(Arc::new(lock));
            }
            if start.elapsed() > patience {
                return Err(GitError::AlreadyWorking);
            }
            sleep(PAUSE).await;
        }
    }

    /// `None` if someone else has it. The file stays, or two could have a lock
    /// on two files with the same name.
    pub fn try_take(path: &Path) -> Result<Option<Self>, GitError> {
        let mut options = OpenOptions::new();
        let options = options.write(true).create(true).truncate(false);
        let file = options.open(path);
        let file = file.map_err(|error| GitError::file(path, &error))?;
        match file.try_lock() {
            Ok(()) => Ok(Some(Self { _file: file })),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(error)) => Err(GitError::file(path, &error)),
        }
    }
}
