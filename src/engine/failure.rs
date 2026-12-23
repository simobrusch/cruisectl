//! Why a step of a change failed, and what that says about Jira.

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
    /// Whether Jira may have made the step nevertheless, at least in part. The
    /// ports promise that any other error is certain.
    pub fn is_unclear(&self) -> bool {
        matches!(
            self,
            Self::NoAnswer | Self::Port(PortError::NoAnswer(_) | PortError::Other(_))
        )
    }

    /// Whether Jira surely made nothing, and could make the same in a moment.
    pub fn is_for_now(&self) -> bool {
        matches!(
            self,
            Self::NotLogged(_)
                | Self::Port(
                    PortError::Busy { .. }
                        | PortError::Offline
                        | PortError::NotSent(_)
                        | PortError::NotYet(_)
                )
        )
    }

    /// Whether only Jira can say where the stories are now.
    pub fn needs_check(&self) -> bool {
        self.is_changed() || self.is_unclear() || matches!(self, Self::Overtaken)
    }

    /// Whether Jira gave no answer at all, which may mean that it hangs.
    pub fn is_silence(&self) -> bool {
        matches!(self, Self::NoAnswer | Self::Port(PortError::NoAnswer(_)))
    }

    pub fn is_changed(&self) -> bool {
        matches!(self, Self::Port(PortError::Changed { .. }))
    }
}
