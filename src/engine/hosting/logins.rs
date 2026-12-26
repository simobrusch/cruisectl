//! Looks after the logins of agents: what steps have left that nobody ended.

use async_trait::async_trait;

use crate::agent::{Logins, Runner};
use crate::ai::Program;

#[async_trait]
pub trait AgentLogins: Send + Sync {
    /// Settles what is left, and says what the user should know. It can wait for a
    /// service.
    async fn settle(&self) -> Logins;
}

#[async_trait]
impl AgentLogins for Runner {
    async fn settle(&self) -> Logins {
        // Has nothing to say, since its keys are never renewed.
        self.settle_logins(Program::OpenCode).await;
        self.settle_logins(Program::Claude).await
    }
}
