//! Where an agent works, and who lets it.

use std::path::PathBuf;

use async_trait::async_trait;
use tokio_util::sync::CancellationToken;

use super::{AgentEnd, StepJob};
use crate::ai::Program;
use crate::domain::work::WorkId;
use crate::git::AgentGit;
use crate::pty::{AgentHome, Limits, Network};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentPlace {
    /// The folder with the files of the work.
    pub folder: PathBuf,
    /// The Git folder of the agent, which it finds there in place of the user's.
    pub git: PathBuf,
    /// Folders that it finds empty, such as those of submodules.
    pub covered: Vec<PathBuf>,
    /// What else the agent may read.
    pub reads: Vec<PathBuf>,
    /// An existing folder for this step. What an agent leaves there, the next
    /// one in it can read.
    pub temp: PathBuf,
    /// What tests may reach: servers with packages, and a port of this computer. An
    /// agent that may change files gets the servers as well, besides its service. It
    /// comes from the settings of the user, never from the repo.
    pub network: Network,
}

impl AgentPlace {
    /// Nothing can be reached from there.
    pub fn new(git: &AgentGit, temp: PathBuf) -> Self {
        Self {
            folder: git.folder.clone(),
            git: git.git.clone(),
            covered: git.submodules.clone(),
            reads: git.reads.clone(),
            temp,
            network: Network::default(),
        }
    }

    /// For the sandbox. Without `may_write`, only the temporary folder and the
    /// home can be changed.
    pub(super) fn limits(
        &self,
        home: Option<AgentHome>,
        may_write: bool,
        network: Network,
    ) -> Limits {
        Limits::Agent {
            folder: self.folder.clone(),
            git: self.git.clone(),
            may_write,
            covered: self.covered.clone(),
            reads: self.reads.clone(),
            home: home.map(Box::new),
            temp: self.temp.clone(),
            network,
        }
    }
}

/// Runs an agent for one step.
#[async_trait]
pub trait StepRunner: Send + Sync {
    /// Why no agent may start with what a company has set for this program on this
    /// computer. Made-up ones know no company.
    async fn why_company_stops(&self, _program: Program) -> Option<String> {
        None
    }

    /// Ends only when nothing of the agent runs any more, also after `stop`.
    async fn run(
        &self,
        work: &WorkId,
        place: &AgentPlace,
        job: StepJob,
        stop: CancellationToken,
    ) -> AgentEnd;
}
