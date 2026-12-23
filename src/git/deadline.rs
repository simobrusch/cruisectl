//! The time that one action may work on a story.

use std::time::Duration;

use tokio::time::{Instant, timeout_at};

use super::error::GitError;
use super::work_folder::WorkFolder;

/// Counts for all of our own steps together. Nobody else can work on the story
/// meanwhile, and an agent decides how much there is to do.
#[derive(Debug)]
pub(super) struct Deadline {
    end: Instant,
    branch: String,
}

impl Deadline {
    pub fn new(folder: &WorkFolder, time: Duration) -> Self {
        Self {
            end: Instant::now() + time,
            branch: folder.branch.clone(),
        }
    }

    /// Only for steps that may be stopped at any point.
    pub async fn limit<T>(
        &self,
        work: impl Future<Output = Result<T, GitError>>,
    ) -> Result<T, GitError> {
        let done = timeout_at(self.end, work).await;
        done.unwrap_or_else(|_| Err(GitError::TookTooLong(self.branch.clone())))
    }

    /// For a step that has a limit of its own, since others decide how long it
    /// takes. It doesn't count.
    pub async fn outside<T>(&mut self, work: impl Future<Output = T>) -> T {
        let start = Instant::now();
        let done = work.await;
        self.end += start.elapsed();
        done
    }
}
