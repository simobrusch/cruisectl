//! Why a step of a change failed, and what that says about Jira.

use super::board::Step;
use crate::ports::PortError;

/// Why Jira did not make a step.
#[derive(Clone, Debug)]
pub enum Failure {
    /// The change ended before its turn.
    NotSent,
    NoAnswer,
    Port(PortError),
    /// Someone else moved a story, so the step was not sent.
    Overtaken,
    /// The log could not be saved, so the change was not sent.
    NotLogged(String),
}

impl Failure {
    /// Whether Jira may have made the step nevertheless, at least in part.
    pub fn is_unclear(&self, step: &Step) -> bool {
        match self {
            Self::NoAnswer | Self::Port(PortError::NoAnswer(_) | PortError::Other(_)) => true,
            Self::Port(_) => step.is_divisible(),
            Self::NotSent | Self::Overtaken | Self::NotLogged(_) => false,
        }
    }

    /// Whether only Jira can say where the stories are now.
    pub fn needs_check(&self, step: &Step) -> bool {
        self.is_changed() || self.is_unclear(step) || matches!(self, Self::Overtaken)
    }

    /// Whether Jira gave no answer at all, which may mean that it hangs.
    pub fn is_silence(&self) -> bool {
        matches!(self, Self::NoAnswer | Self::Port(PortError::NoAnswer(_)))
    }

    /// Whether the user has to decide something first.
    pub fn is_question(&self) -> bool {
        matches!(
            self,
            Self::Port(PortError::Choose(_) | PortError::NeedsFields(_))
        )
    }

    pub fn is_changed(&self) -> bool {
        matches!(self, Self::Port(PortError::Changed { .. }))
    }
}
