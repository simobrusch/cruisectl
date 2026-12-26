//! Why a step or a test wasn't even started.

use std::fmt;

use super::home::HomeError;
use crate::ai::AiError;
use crate::pty::StartError;

/// Why nothing was started.
pub(super) enum Refusal {
    Home(HomeError),
    TooLarge,
    /// The program is another one than cruisectl knows.
    Version(AiError),
    /// What a company has set for the program, as a sentence.
    Company(String),
    /// The program didn't answer a question about itself.
    Silent,
    /// The disk is nearly full.
    NoRoom,
    /// It was stopped before the agent began.
    Stopped,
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
            Self::Home(HomeError::NoKey(service)) => write!(
                f,
                "There is no API key for {service} in the login of the agents. They can't use a \
                 login with an account there. Log in for the agents again, and choose the key."
            ),
            Self::Home(HomeError::Lost) => f.write_str("The conversation of the agent is gone."),
            Self::Home(HomeError::Unusable(why)) | Self::Company(why) => f.write_str(why),
            Self::Version(error) => error.fmt(f),
            Self::Silent => f.write_str(
                "The program of the agent didn't answer a question about itself, so the agent \
                 didn't start. If that happens again, start the program yourself and see what it \
                 says.",
            ),
            Self::NoRoom => {
                f.write_str("The disk of this computer is nearly full. Make room, then go on.")
            }
            Self::Stopped => f.write_str("It was stopped."),
            Self::TooLarge => f.write_str("The agent can't be told more than 10 MB."),
            Self::Start(error) => error.fmt(f),
        }
    }
}

impl Refusal {
    /// In a few words, and whether it helps to try again.
    pub fn why(&self) -> (&'static str, bool) {
        match self {
            Self::Home(HomeError::Lost) => ("The conversation of the agent is gone", true),
            Self::Version(_) => (
                "Agents can't use this version of the program, its own words say why",
                false,
            ),
            Self::Company(_) => (
                "Settings of your company for this program stop agents, its own words say which",
                false,
            ),
            Self::Silent => ("The program of the agent doesn't answer", true),
            Self::NoRoom => (
                "The disk of this computer is nearly full, so the agent was not started",
                false,
            ),
            Self::Stopped => ("It was stopped", true),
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
