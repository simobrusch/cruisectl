//! The programs as the engine sees them, so that a demo can have made-up ones.

use async_trait::async_trait;
use tokio_util::sync::CancellationToken;

use super::{AiError, Choice, Host, Job, Reply, Status, run, status};

#[async_trait]
pub trait Programs: Send + Sync {
    /// Sends no text.
    async fn status(&self, choice: &Choice) -> Status;

    async fn run(
        &self,
        choice: &Choice,
        job: &Job,
        cancel: &CancellationToken,
    ) -> Result<Reply, AiError>;
}

#[async_trait]
impl Programs for Host {
    async fn status(&self, choice: &Choice) -> Status {
        status(self, choice).await
    }

    async fn run(
        &self,
        choice: &Choice,
        job: &Job,
        cancel: &CancellationToken,
    ) -> Result<Reply, AiError> {
        run(self, choice, job, cancel).await
    }
}
