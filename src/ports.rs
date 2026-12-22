//! What cruisectl needs from Jira, GitHub and the coding agents.

use std::error::Error;
use std::fmt;
use std::sync::Arc;

use async_trait::async_trait;

use crate::domain::{Person, Pr, Run, Session, Sprint, Story, StoryKey};

#[derive(Clone, Debug, PartialEq)]
pub struct JiraData {
    pub me: Person,
    pub sprints: Vec<Sprint>,
    /// Board columns from left to right.
    pub columns: Vec<String>,
    pub stories: Vec<Story>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitHubData {
    pub prs: Vec<Pr>,
    pub runs: Vec<Run>,
}

#[async_trait]
pub trait Jira: Send + Sync {
    async fn fetch(&self) -> Result<JiraData, PortError>;

    /// Moves the story, if it is still in the column `from`.
    async fn move_story(&self, key: &StoryKey, from: &str, to: &str) -> Result<(), PortError>;

    /// Puts the story before another one, or last when `before` is `None`.
    async fn rank(&self, key: &StoryKey, before: Option<&StoryKey>) -> Result<(), PortError>;

    /// Moves the stories into a sprint, or into the backlog when `sprint` is `None`.
    ///
    /// This is not all or nothing: after any error, some of several stories
    /// may have moved.
    async fn set_sprint(&self, keys: &[StoryKey], sprint: Option<u64>) -> Result<(), PortError>;
}

#[async_trait]
pub trait GitHub: Send + Sync {
    async fn fetch(&self) -> Result<GitHubData, PortError>;
}

#[async_trait]
pub trait Agents: Send + Sync {
    async fn sessions(&self) -> Result<Vec<Session>, PortError>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PortError {
    /// The service of this name is not set up.
    NotConnected(&'static str),
    Offline,
    /// The service said no and did not make the change; the text says why.
    Refused(String),
    /// Someone else changed it first.
    Changed {
        now: String,
    },
    /// Anything else. It is unknown whether the change was made.
    Other(String),
}

impl fmt::Display for PortError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotConnected(service) => write!(f, "No connection to {service} yet."),
            Self::Offline => f.write_str("You're offline."),
            Self::Refused(text) | Self::Other(text) => f.write_str(text),
            Self::Changed { now } => {
                write!(f, "It changed in the meantime. It is now in {now}.")
            }
        }
    }
}

impl Error for PortError {}

/// The services cruisectl talks to.
#[derive(Clone)]
pub struct Ports {
    pub jira: Arc<dyn Jira>,
    pub github: Arc<dyn GitHub>,
    pub agents: Arc<dyn Agents>,
}

/// Ports that answer every call with [`PortError::NotConnected`].
pub fn not_connected() -> Ports {
    Ports {
        jira: Arc::new(NotConnected),
        github: Arc::new(NotConnected),
        agents: Arc::new(NotConnected),
    }
}

struct NotConnected;

impl NotConnected {
    fn refuse<T>(service: &'static str) -> Result<T, PortError> {
        Err(PortError::NotConnected(service))
    }
}

#[async_trait]
impl Jira for NotConnected {
    async fn fetch(&self) -> Result<JiraData, PortError> {
        Self::refuse("Jira")
    }

    async fn move_story(&self, _: &StoryKey, _: &str, _: &str) -> Result<(), PortError> {
        Self::refuse("Jira")
    }

    async fn rank(&self, _: &StoryKey, _: Option<&StoryKey>) -> Result<(), PortError> {
        Self::refuse("Jira")
    }

    async fn set_sprint(&self, _: &[StoryKey], _: Option<u64>) -> Result<(), PortError> {
        Self::refuse("Jira")
    }
}

#[async_trait]
impl GitHub for NotConnected {
    async fn fetch(&self) -> Result<GitHubData, PortError> {
        Self::refuse("GitHub")
    }
}

#[async_trait]
impl Agents for NotConnected {
    async fn sessions(&self) -> Result<Vec<Session>, PortError> {
        Self::refuse("any agent")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::StoryKey;

    #[tokio::test]
    async fn nothing_is_connected() {
        let ports = not_connected();
        let key = StoryKey("PAY-1".into());
        let jira = Err(PortError::NotConnected("Jira"));

        assert_eq!(ports.jira.fetch().await.map(|_| ()), jira);
        assert_eq!(ports.jira.move_story(&key, "To Do", "Done").await, jira);
        assert_eq!(ports.jira.rank(&key, None).await, jira);
        assert_eq!(ports.jira.set_sprint(&[], None).await, jira);
        assert_eq!(
            ports.github.fetch().await.map(|_| ()),
            Err(PortError::NotConnected("GitHub"))
        );
        assert_eq!(
            ports.agents.sessions().await.map(|_| ()),
            Err(PortError::NotConnected("any agent"))
        );
    }

    #[test]
    fn errors_read_as_plain_english() {
        let cases = [
            (
                PortError::NotConnected("Jira"),
                "No connection to Jira yet.",
            ),
            (
                PortError::NotConnected("any agent"),
                "No connection to any agent yet.",
            ),
            (PortError::Offline, "You're offline."),
            (PortError::Refused("Not allowed.".into()), "Not allowed."),
            (
                PortError::Changed { now: "Done".into() },
                "It changed in the meantime. It is now in Done.",
            ),
            (PortError::Other("Jira is slow.".into()), "Jira is slow."),
        ];

        for (error, text) in cases {
            assert_eq!(error.to_string(), text);
        }
    }
}
