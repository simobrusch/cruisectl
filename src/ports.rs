//! What cruisectl needs from Jira, GitHub and the coding agents.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use jiff::Timestamp;
use uuid::Uuid;

use crate::domain::{
    BoardKind, Changed, Column, Created, Denied, FieldAnswer, HistoryMark, IssueId, JiraAccount,
    Landed, NewStory, OpenStory, Person, PostKind, Session, Spot, Sprint, SprintContents,
    SprintFacts, Status, StatusId, Story, StoryChange, StoryDetails, StoryForm, StoryKey,
    list_name,
};
use crate::pty::Launch;

mod about_repo;
mod error;
mod github;
mod hands;
mod not_connected;
mod post;
mod sprints;

pub use about_repo::{AboutRepo, NamedTemplate};
pub use error::{LoginProblem, PortError, no_connection};
pub use github::{
    Found, GitHub, GitHubAsk, GitHubData, GitHubFetched, GitHubHands, GitHubItem, GitHubPart,
    PrTexts, RunId, Sent, other_login,
};
pub use hands::{FewHands, LoopDeed, LoopHands};
use not_connected::NotConnected;
pub use not_connected::not_connected;
pub use post::{
    CommentEdit, LostPost, NewComment, NewPost, NotPosted, OpenPost, OpenedComment, Posted,
    WorkEntry,
};
use sprints::no_sprints;
pub use sprints::{NewSprint, SprintStart};

/// How long the caller waits for a change. An adapter has to be done before
/// that: nobody could tell what became of a change that is still on its way.
pub const CHANGE_LIMIT: Duration = Duration::from_secs(20);

/// The same for a deed on GitHub, which can need a read first and stands in line
/// behind other changes.
pub const DEED_LIMIT: Duration = Duration::from_secs(50);

/// How long somebody waits for something to look at on GitHub. An adapter that
/// runs out of time before that can still give what it has.
pub const LOOK_LIMIT: Duration = Duration::from_secs(32);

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
    /// The lists that are too long to be read in full, always as they are now.
    pub cut: Vec<Part>,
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

    /// Deletes the story with this key and mark, if nobody did anything with it
    /// since it was created and the user may do that. Without `is_sure`, it only
    /// says whether that is so. Call it once with `is_sure`: a lost answer
    /// doesn't tell whether the story is gone.
    async fn take_back(&self, _: &StoryKey, _: Uuid, _is_sure: bool) -> Result<(), PortError> {
        Err(cannot_create())
    }

    /// The story as it is now, and which of its fields the user may change.
    async fn open_story(&self, _: &StoryKey) -> Result<OpenStory, PortError> {
        Err(cannot_edit())
    }

    /// Writes only the changed fields, after a look at what the story has now. What
    /// others wrote meanwhile stays: other fields and other blocks of the
    /// description keep it, and for the same ones nothing is sent.
    async fn edit_story(&self, _: &StoryChange) -> Result<Changed, PortError> {
        Err(cannot_edit())
    }

    /// How far the history of the story goes now, `None` if Jira doesn't tell.
    async fn history_mark(&self, _: &StoryKey) -> Result<Option<HistoryMark>, PortError> {
        Ok(None)
    }

    /// Looks what Jira has of a change whose answer got lost.
    async fn find_change(&self, _: &StoryChange) -> Result<Landed, PortError> {
        Err(cannot_edit())
    }

    /// What there is to write a comment or log time with. An error says why that
    /// isn't possible for this story.
    async fn open_post(&self, _: &StoryKey, _: &PostKind) -> Result<OpenPost, PortError> {
        Err(cannot_post())
    }

    /// Sends a comment, a change of one or logged time. Call this once for a mark.
    async fn post(&self, _: &NewPost) -> Result<Posted, NotPosted> {
        Err(cannot_post().into())
    }

    /// What the service has of this one, after an answer got lost. A `None` soon
    /// after it was sent proves nothing.
    async fn find_post(&self, _: &LostPost) -> Result<Option<Posted>, PortError> {
        Err(cannot_post())
    }

    /// The active and the future sprints of the board, in Jira's order.
    async fn sprints(&self) -> Result<Vec<SprintFacts>, PortError> {
        Err(no_sprints())
    }

    /// A sprint in any state, as it is right now.
    async fn sprint(&self, _: u64) -> Result<SprintFacts, PortError> {
        Err(no_sprints())
    }

    /// Everything in the sprint, read without the filter of the board. It is an
    /// error if anything can't be read: what is missing here would be lost from
    /// sight with the sprint.
    async fn sprint_contents(&self, _: u64) -> Result<SprintContents, PortError> {
        Err(no_sprints())
    }

    /// What the user surely may not do in these projects. A right that can't be
    /// read isn't there, because that is no clear no.
    async fn denied(&self, _projects: &[String]) -> Result<Vec<Denied>, PortError> {
        Ok(Vec::new())
    }

    /// Creates a sprint behind the others of the board. Jira would take the same
    /// one twice.
    async fn create_sprint(&self, _: &NewSprint) -> Result<(), PortError> {
        Err(no_sprints())
    }

    /// It is refused if the sprint isn't as expected any more.
    async fn start_sprint(&self, _: &SprintStart) -> Result<(), PortError> {
        Err(no_sprints())
    }

    /// Takes stories, which this board may not show, out of the sprint and into the
    /// backlogs of their own boards. Returns those that Jira refused, and those
    /// that aren't in the sprint any more. Takes at most 50.
    async fn drop_from_sprint(
        &self,
        _sprint: u64,
        _stories: &[IssueId],
    ) -> Result<Vec<IssueId>, PortError> {
        Err(no_sprints())
    }

    /// Ends the sprint for good. It is refused if it isn't active or
    /// isn't called like this any more. The caller has looked at what is in it.
    async fn close_sprint(&self, _: &SprintFacts) -> Result<(), PortError> {
        Err(no_sprints())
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
pub trait Agents: Send + Sync {
    async fn sessions(&self) -> Result<Vec<Session>, PortError>;

    /// The agents of a demo, which start with it in this folder. Nothing else
    /// ever starts one without being asked to.
    fn of_demo(&self, _folder: &Path) -> Vec<DemoAgent> {
        Vec::new()
    }

    /// What plays an agent that was told this in a demo.
    fn play(&self, _instructions: &str) -> Option<Launch> {
        None
    }
}

/// A program that plays an agent.
pub struct DemoAgent {
    /// Of the session that this one brings to life.
    pub session: Session,
    pub launch: Launch,
}

fn cannot_create() -> PortError {
    PortError::NotSent("Stories can't be created here.".into())
}

fn cannot_edit() -> PortError {
    PortError::NotSent("Stories can't be edited here.".into())
}

fn cannot_post() -> PortError {
    PortError::NotSent("Comments can't be written here.".into())
}

/// The services cruisectl talks to.
#[derive(Clone)]
pub struct Ports {
    pub jira: Arc<dyn Jira>,
    pub github: Arc<dyn GitHub>,
    /// Only for what the user does. Never hand this on to code of an agent.
    pub hands: Arc<dyn GitHubHands>,
    pub agents: Arc<dyn Agents>,
}

#[cfg(test)]
mod tests;
