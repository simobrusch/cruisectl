//! Why a step or a test wasn't even started.

use std::fmt;

use super::home::HomeError;
use crate::pty::StartError;

/// Why nothing was started.
pub(super) enum Refusal {
    Home(HomeError),
    TooLarge,
    Start(StartError),
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Home(HomeError::NoLogin) => f.write_str("There is no login for agents yet."),
            Self::Home(HomeError::OtherAccount) => f.write_str(
                "The login of the agents isn't surely the one that you logged in with, so nothing \
                 uses it. Log in for the agents again.",
            ),
            Self::Home(HomeError::Busy(why) | HomeError::Unusable(why)) => f.write_str(why),
            Self::TooLarge => f.write_str("The agent can't be told more than 10 MB."),
            Self::Start(error) => error.fmt(f),
        }
    }
}

impl Refusal {
    /// In a few words, and whether it helps to try again.
    pub fn why(&self) -> (&'static str, bool) {
        match self {
            Self::Home(HomeError::Busy(_)) => ("The home of the agents can't be used now", true),
            Self::Home(_) => ("The home of the agents can't be used", false),
            Self::TooLarge => (
                "The task is larger than the 10 MB that an agent takes",
                false,
            ),
            Self::Start(error) => match error {
                StartError::NoProgram(_) => ("The program of the agent isn't installed", false),
                StartError::NoSandbox(_) => (
                    "Agents only run in a sandbox, and it doesn't work here",
                    false,
                ),
                StartError::Unsafe(_) => (
                    "The agent was not started, because its limits would not hold",
                    false,
                ),
                StartError::NoFolder(_) => ("The folder of the work can't be opened", false),
                StartError::NotRunnable(_) | StartError::NoInterpreter { .. } => {
                    ("The program of the agent can't be run", false)
                }
                StartError::Io(_) => ("The system could not start the agent", true),
            },
        }
    }
}
