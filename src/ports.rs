//! What cruisectl needs from Jira, GitHub and the coding agents.

use std::error::Error;
use std::fmt;
use std::sync::Arc;

use async_trait::async_trait;
use jiff::Timestamp;

use crate::domain::{
    Choice, Column, FieldAnswer, FieldAsk, IssueId, Person, Pr, Run, Session, Spot, Sprint, Status,
    StatusId, Story, StoryKey,
};

#[derive(Clone, Debug, PartialEq)]
pub struct JiraData {
    pub me: Person,
    pub sprints: Vec<Sprint>,
    /// Board columns from left to right.
    pub columns: Vec<Column>,
    pub stories: Vec<Story>,
}

/// What a fetch has to look at.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ask {
    /// Stories that we changed a moment ago. Jira's lists can lag behind, so
    /// these have to be read in another way.
    pub changed: Vec<IssueId>,
    /// The caller does not have the last answer, so it needs all data.
    pub whole: bool,
}

impl Ask {
    pub fn everything() -> Self {
        Self {
            changed: Vec::new(),
            whole: true,
        }
    }
}

/// The answer to a fetch.
#[derive(Clone, Debug, PartialEq)]
pub struct Fetched {
    /// `None` if nothing changed since the last answer, which also goes for
    /// the stories that the caller named. Only allowed without [`Ask::whole`].
    pub data: Option<JiraData>,
    /// What couldn't be read. `data` has nothing of these parts, or old copies
    /// from an earlier answer, which can lack our own changes. So the caller
    /// keeps what it has, and takes a copy only if it has nothing. A story from
    /// [`Ask::changed`] may be absent or old if its list is one of them.
    pub missing: Vec<Part>,
    /// Names parts that are missing or old.
    pub problems: Vec<String>,
}

/// A part of [`JiraData`] that can fail alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Part {
    Columns,
    Sprints,
    /// The stories of this sprint, or of the backlog for `None`.
    Stories(Option<u64>),
}

/// A story that goes into another status.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatusMove {
    pub id: IssueId,
    pub key: StoryKey,
    pub expected: StatusId,
    /// All statuses of the target column; for an undo only the old one.
    pub to: Vec<StatusId>,
    pub via: Option<String>,
    pub fields: Vec<FieldAnswer>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    Before(StoryKey),
    After(StoryKey),
}

/// A story that gets another place in its sprint or in the backlog.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RankMove {
    pub id: IssueId,
    pub key: StoryKey,
    pub place: Place,
    /// Where the story should still be, compared with [`Spot::is_same_place`]:
    /// one of its neighbors may have moved.
    pub expected: Spot,
}

/// Stories that go into a sprint, or into the backlog when `to` is `None`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SprintMove {
    pub stories: Vec<Moving>,
    pub to: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Moving {
    pub id: IssueId,
    pub key: StoryKey,
    /// The sprint it should still be in; `None` for the backlog.
    pub expected: Option<u64>,
}

/// A story that did not move although others did, and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
    pub key: StoryKey,
    pub why: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitHubData {
    pub prs: Vec<Pr>,
    pub runs: Vec<Run>,
}

#[async_trait]
pub trait Jira: Send + Sync {
    async fn fetch(&self, ask: &Ask) -> Result<Fetched, PortError>;

    /// Moves the story and returns the status it has now.
    ///
    /// The expected status is checked first. Any other one is
    /// [`PortError::Changed`], even if it is a target status: then someone else
    /// moved the story, and an undo of ours must not take that back. A story
    /// that is expected in one of the target statuses stays there.
    async fn move_story(&self, change: &StatusMove) -> Result<Status, PortError>;

    /// Puts the story before or after another one of the same list. It is
    /// [`PortError::Changed`] if the story is no longer where it is expected.
    async fn rank(&self, change: &RankMove) -> Result<(), PortError>;

    /// Puts the stories at the end of the sprint or the backlog, in the given
    /// order. If Jira puts them elsewhere, the adapter has to rank them.
    ///
    /// Returns the stories that Jira refused, and those that are not in the
    /// expected sprint; the others moved.
    ///
    /// An error means that nothing moved, or that it is unknown what did:
    /// some of several stories may have moved.
    async fn set_sprint(&self, change: &SprintMove) -> Result<Vec<Refusal>, PortError>;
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
    /// The service wants no requests before this time.
    Busy {
        until: Timestamp,
    },
    Login(LoginProblem),
    /// There are several ways to make the change, and the user has to pick one.
    Choose(Vec<Choice>),
    /// The change needs these fields.
    NeedsFields(Vec<FieldAsk>),
    /// The service gave no answer of its own, for example because the time was
    /// up, the connection broke off after the request was sent, or the service
    /// has a problem. The text only says why. For a change, it is
    /// unknown whether it was made. [`PortError::Offline`] is only for requests
    /// that surely did not reach the service.
    NoAnswer(String),
    /// Anything else, such as an answer that makes no sense. It is unknown
    /// whether the change was made.
    Other(String),
}

/// Why a service does not let us in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoginProblem {
    Rejected,
    MissingScope,
    Blocked,
    NoLicense,
}

impl fmt::Display for LoginProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Rejected => {
                "The login was rejected. The token may be wrong or expired. \
                 Create a new one and log in again."
            }
            Self::MissingScope => {
                "The token doesn't allow this. Create one with more permissions and log in again."
            }
            Self::Blocked => {
                "The login is blocked. Log in once with your browser, then sync again."
            }
            Self::NoLicense => {
                "Your account has no access to this service. Ask an administrator for it."
            }
        })
    }
}

impl fmt::Display for PortError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotConnected(service) => write!(f, "No connection to {service} yet."),
            Self::Offline => f.write_str("You're offline."),
            Self::Refused(text) | Self::NoAnswer(text) | Self::Other(text) => f.write_str(text),
            Self::Changed { now } => {
                write!(f, "It changed in the meantime. It is now in {now}.")
            }
            Self::Busy { until } => {
                let until = until.strftime("%H:%M");
                write!(f, "The service is busy. Try again after {until} UTC.")
            }
            Self::Login(problem) => problem.fmt(f),
            Self::Choose(options) => {
                let options: Vec<&str> = options.iter().map(|x| x.label.as_str()).collect();
                write!(f, "Jira knows several ways: {}.", options.join(", "))
            }
            Self::NeedsFields(fields) => {
                let names: Vec<&str> = fields.iter().map(|x| x.name.as_str()).collect();
                write!(f, "Jira needs more for this: {}.", names.join(", "))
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
    async fn fetch(&self, _: &Ask) -> Result<Fetched, PortError> {
        Self::refuse("Jira")
    }

    async fn move_story(&self, _: &StatusMove) -> Result<Status, PortError> {
        Self::refuse("Jira")
    }

    async fn rank(&self, _: &RankMove) -> Result<(), PortError> {
        Self::refuse("Jira")
    }

    async fn set_sprint(&self, _: &SprintMove) -> Result<Vec<Refusal>, PortError> {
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
mod tests;
