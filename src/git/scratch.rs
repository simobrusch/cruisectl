//! Folders for what is not complete yet, or no longer needed.
//!
//! Whatever has its final name is complete: it was built here and then renamed.
//! What a killed process left behind is deleted at the next start.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use uuid::Uuid;

use super::error::GitError;
use super::files::{on_disk, private_folder};
use super::lock::Lock;
use super::walk::delete;

const LOCK: &str = "lock";
/// Others may have much to delete.
const PATIENCE: Duration = Duration::from_secs(60);

#[derive(Debug)]
pub(super) struct Scratch {
    folder: PathBuf,
    /// Shows others that this one is in use.
    _lock: Lock,
}

impl Scratch {
    pub async fn open(root: &Path) -> Result<Arc<Self>, GitError> {
        let root = private_folder(root)?;
        // While someone else starts, its folder has no lock yet.
        let _starting = Lock::wait(root.join(LOCK), PATIENCE).await?;
        on_disk(move || {
            for entry in fs::read_dir(&root).into_iter().flatten().flatten() {
                let folder = entry.path();
                let is_left = folder.is_dir()
                    && Lock::try_take(&folder.join(LOCK)).is_ok_and(|lock| lock.is_some());
                if is_left && let Err(error) = delete(&folder) {
                    tracing::warn!("could not delete a temporary folder: {}", error.kind());
                }
            }
            let folder = private_folder(&root.join(Uuid::new_v4().to_string()))?;
            let lock = Lock::try_take(&folder.join(LOCK))?;
            let lock = lock.ok_or(GitError::AlreadyWorking)?;
            Ok(Arc::new(Self {
                folder,
                _lock: lock,
            }))
        })
        .await
    }

    pub fn folder(self: &Arc<Self>) -> Result<Temp, GitError> {
        let folder = self.folder.join(Uuid::new_v4().to_string());
        Ok(Temp {
            path: private_folder(&folder)?,
            _scratch: Arc::clone(self),
        })
    }

    /// A free name, to move something here.
    pub fn name(&self) -> PathBuf {
        self.folder.join(Uuid::new_v4().to_string())
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = delete(&self.folder);
    }
}

/// Deleted when it is no longer used, unless it was moved away.
#[derive(Debug)]
pub(super) struct Temp {
    pub path: PathBuf,
    _scratch: Arc<Scratch>,
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = delete(&self.path);
    }
}
