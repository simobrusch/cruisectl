//! What cruisectl needs from Jira, GitHub and the coding agents.

use std::error::Error;
use std::fmt;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use jiff::Timestamp;
use uuid::Uuid;

use crate::domain::{
    BoardKind, Choice, Column, Created, Denied, FieldAnswer, FieldAsk, IssueId, JiraAccount,
    NewStory, Person, Pr, Run, Session, Spot, Sprint, Status, StatusId, Story, StoryDetails,
    StoryForm, StoryKey, list_name,
};
use crate::paths::with_profile;
use crate::pty::Launch;

/// How long the caller waits for a change. An adapter has to be done before
/// that: nobody could tell what became of a change that is still on its way.
pub const CHANGE_LIMIT: Duration = Duration::from_secs(20);

#[derive(Clone, Debug, PartialEq)]
pub struct JiraData {
    pub me: Person,
    pub board: BoardKind,
    pub sprints: Vec<Sprint>,
    /// Board columns from left to right.
    pub columns: Vec<Column>,
    pub stories: Vec<Story>,
    /// Empty as long as nobody knows.
    pub denied: Vec<Denied>,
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

/// Why stories could not be planned, or perhaps only some of them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unplanned {
    pub error: PortError,
    /// The stories that surely did not move, even if the others may have, and
    /// never all of them. One can be where it should go because someone else
    /// put it there.
    pub refused: Vec<Refusal>,
}

impl From<PortError> for Unplanned {
    fn from(error: PortError) -> Self {
        Self {
            error,
            refused: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitHubData {
    pub prs: Vec<Pr>,
    pub runs: Vec<Run>,
}

impl JiraData {
    /// How to call this sprint, or for `None` where the stories without one are.
    pub fn list_name(&self, sprint: Option<u64>) -> String {
        list_name(sprint, &self.sprints, self.board)
    }
}

/// Whom a call to Jira would be for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AccountNow {
    /// Such as in the demo, or if the settings can't be read.
    Unknown,
    /// The settings have none.
    Nobody,
    Known(JiraAccount),
}

impl AccountNow {
    pub fn known(&self) -> Option<JiraAccount> {
        match self {
            Self::Known(account) => Some(account.clone()),
            Self::Unknown | Self::Nobody => None,
        }
    }
}

/// One login, which never becomes that of another account.
pub struct Current {
    pub account: AccountNow,
    /// `None` if the port has only one.
    pub jira: Option<Arc<dyn Jira>>,
}

#[async_trait]
pub trait Jira: Send + Sync {
    async fn fetch(&self, ask: &Ask) -> Result<Fetched, PortError>;

    /// Everything there is to read about the story. If it still has
    /// `known_comments` comments, only the newest ones have to be there.
    async fn details(
        &self,
        key: &StoryKey,
        known_comments: Option<u64>,
    ) -> Result<StoryDetails, PortError>;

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
    /// After [`PortError::NoAnswer`] and [`PortError::Other`], it is unknown
    /// which of the stories moved. After any other error, none did. Once some
    /// moved, what stops the rest is a refusal of those.
    async fn set_sprint(&self, change: &SprintMove) -> Result<Vec<Refusal>, Unplanned>;

    /// What to fill in for a new story. Without a project it's the one of the
    /// board, and without a work type the usual one.
    async fn form(&self, _: Option<&str>, _: Option<&str>) -> Result<StoryForm, PortError> {
        Err(cannot_create())
    }

    /// Creates the story. Nothing is sent if Jira wants something that the
    /// story lacks. Call this once for a mark: Jira would take the same story
    /// twice.
    async fn create(&self, _: &NewStory) -> Result<Created, PortError> {
        Err(cannot_create())
    }

    /// Gives a story its estimate in points.
    async fn estimate(&self, _: &IssueId, _: f32) -> Result<(), PortError> {
        Err(cannot_create())
    }

    /// Looks for a story of ours with one of these marks, among those created
    /// `since` then. Jira's search lags behind, so `None` proves nothing for the
    /// first minutes.
    async fn find_created(
        &self,
        _project: &str,
        _marks: &[Uuid],
        _since: Timestamp,
    ) -> Result<Option<(Uuid, Created)>, PortError> {
        Err(cannot_create())
    }

    /// The login that counts now. Whoever talks about data of an account uses
    /// this one, so that nothing goes to another one that takes its place.
    fn current(&self) -> Current {
        Current {
            account: AccountNow::Unknown,
            jira: None,
        }
    }

    /// The user logged in or out, or changed the account in the settings, so
    /// the next call needs the login that is there now.
    fn login_changed(&self) {}

    /// The user asked for a sync, so a login that failed deserves another try.
    fn try_login_again(&self) {}
}

#[async_trait]
pub trait GitHub: Send + Sync {
    async fn fetch(&self) -> Result<GitHubData, PortError>;
}

#[async_trait]
pub trait Agents: Send + Sync {
    async fn sessions(&self) -> Result<Vec<Session>, PortError>;

    /// The agents of a demo, which start with it in this folder. Nothing else
    /// ever starts one without being asked to.
    fn of_demo(&self, _folder: &Path) -> Vec<DemoAgent> {
        Vec::new()
    }
}

/// A program that plays an agent.
pub struct DemoAgent {
    /// Of the session that this one brings to life.
    pub session: Session,
    pub launch: Launch,
}

/// For a change, only [`PortError::NoAnswer`] and [`PortError::Other`] leave open
/// whether it was made. All others are certain: nothing was changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PortError {
    /// The service of this name is not set up. `next` says what to do about it,
    /// if there is something.
    NotConnected {
        service: &'static str,
        next: String,
    },
    Offline,
    /// The service said no and did not make the change; the text says why.
    Refused(String),
    /// Something went wrong before the change was sent; the text says what.
    NotSent(String),
    /// Nothing was changed, because the lists of the service don't agree yet about
    /// where a story is. The same can work in a moment. The text says so.
    NotYet(String),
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
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LoginProblem {
    Rejected,
    MissingScope,
    Blocked,
    NoLicense,
    /// One of the others, in words that fit the profile.
    Told(Box<Self>, String),
}

impl LoginProblem {
    /// Whether the login itself is no good, so that one more try with it can lock
    /// the account. Otherwise it only may not do everything.
    pub fn is_refused(&self) -> bool {
        match self {
            Self::Rejected | Self::Blocked => true,
            Self::MissingScope | Self::NoLicense => false,
            Self::Told(problem, _) => problem.is_refused(),
        }
    }

    /// Whether the token lacks a permission.
    pub fn lacks_scope(&self) -> bool {
        match self {
            Self::MissingScope => true,
            Self::Told(problem, _) => problem.lacks_scope(),
            _ => false,
        }
    }
}

impl fmt::Display for LoginProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Rejected => {
                "Jira didn't accept this login. The token may be wrong or expired. \
                 Create a new one at \
                 https://id.atlassian.com/manage-profile/security/api-tokens, \
                 then run: cruisectl login jira"
            }
            Self::MissingScope => {
                "Your Jira token lacks a scope. Create one without scopes at \
                 https://id.atlassian.com/manage-profile/security/api-tokens, \
                 then run: cruisectl login jira"
            }
            Self::Blocked => {
                "Jira blocked this login after too many wrong ones. \
                 Log in to Jira in your browser once, then try again."
            }
            Self::NoLicense => {
                "Your account can't use Jira Software. \
                 Ask your Jira administrator for access to it."
            }
            Self::Told(_, text) => text,
        })
    }
}

impl fmt::Display for PortError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotConnected { service, next } => {
                let text = no_connection(service);
                write!(f, "{}", format!("{text} {next}").trim_end())
            }
            Self::Offline => f.write_str("You're offline."),
            Self::Refused(text)
            | Self::NotSent(text)
            | Self::NotYet(text)
            | Self::NoAnswer(text)
            | Self::Other(text) => f.write_str(text),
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

impl PortError {
    /// The same for a profile, whose option belongs to the commands in messages.
    #[must_use]
    pub fn in_profile(self, flags: &str) -> Self {
        let Self::Login(problem) = self else {
            return self;
        };
        let text = problem.to_string();
        let full = with_profile(&text, flags);
        Self::Login(if full == text {
            problem
        } else {
            LoginProblem::Told(Box::new(problem), full)
        })
    }
}

fn cannot_create() -> PortError {
    PortError::NotSent("Stories can't be created here.".into())
}

/// How every message about a service that is not set up begins.
pub fn no_connection(service: &str) -> String {
    format!("No connection to {service} yet.")
}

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
    fn refuse<T, E: From<PortError>>(service: &'static str) -> Result<T, E> {
        let next = String::new();
        Err(PortError::NotConnected { service, next }.into())
    }
}

#[async_trait]
impl Jira for NotConnected {
    async fn fetch(&self, _: &Ask) -> Result<Fetched, PortError> {
        Self::refuse("Jira")
    }

    async fn details(&self, _: &StoryKey, _: Option<u64>) -> Result<StoryDetails, PortError> {
        Self::refuse("Jira")
    }

    async fn move_story(&self, _: &StatusMove) -> Result<Status, PortError> {
        Self::refuse("Jira")
    }

    async fn rank(&self, _: &RankMove) -> Result<(), PortError> {
        Self::refuse("Jira")
    }

    async fn set_sprint(&self, _: &SprintMove) -> Result<Vec<Refusal>, Unplanned> {
        Self::refuse("Jira")
    }

    async fn form(&self, _: Option<&str>, _: Option<&str>) -> Result<StoryForm, PortError> {
        Self::refuse("Jira")
    }

    async fn create(&self, _: &NewStory) -> Result<Created, PortError> {
        Self::refuse("Jira")
    }

    async fn estimate(&self, _: &IssueId, _: f32) -> Result<(), PortError> {
        Self::refuse("Jira")
    }

    async fn find_created(
        &self,
        _: &str,
        _: &[Uuid],
        _: Timestamp,
    ) -> Result<Option<(Uuid, Created)>, PortError> {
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
