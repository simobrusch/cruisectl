//! Where an agent works, and who lets it.

use std::path::PathBuf;

use async_trait::async_trait;
use tokio_util::sync::CancellationToken;

use super::{AgentEnd, StepJob};
use crate::domain::work::WorkId;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentPlace {
    /// The folder with the files of the work.
    pub folder: PathBuf,
    /// What else the agent may read.
    pub reads: Vec<PathBuf>,
    pub temp: PathBuf,
    /// The login and the conversations of its program.
    pub home: PathBuf,
}

/// Runs an agent for one step.
#[async_trait]
pub trait StepRunner: Send + Sync {
    /// Ends only when nothing of the agent runs any more, also after `stop`.
    async fn run(
        &self,
        work: &WorkId,
        place: &AgentPlace,
        job: StepJob,
        stop: CancellationToken,
    ) -> AgentEnd;
}
