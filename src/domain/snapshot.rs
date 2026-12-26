//! Everything the engine knows at one moment.

use jiff::{SignedDuration, Timestamp, civil::Date};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use uuid::Uuid;

use super::sprint_name::called;
use super::work::WorkView;
use super::{
    Cancelled, Doubt, Ended, ItemRef, JiraAccount, KeptText, Person, Pr, Repo, Review, ReviewDraft,
    Run, Session, Shell, StatusId, Story, StoryKey, Unsaved, UnsavedEdit, UnsentPost, Verdict,
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sprint {
    pub id: u64,
    pub name: String,
    pub goal: String,
    /// The last day, as a date in UTC.
    pub ends: Option<Date>,
    pub active: bool,
}

/// Names the board itself where otherwise a sprint is named. A Kanban board can
/// have a backlog that is a list of its own, and then its stories go onto the
/// board and off it like into a sprint. Jira counts its sprints from 1.
pub const ON_BOARD: u64 = 0;

/// Where a board has its stories.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum BoardKind {
    /// In sprints and in a backlog.
    #[default]
    Sprints,
    /// All of them are in the columns, as on a Kanban board.
    Columns,
    /// On the board, which is the list [`ON_BOARD`], or in a backlog. The status
    /// says nothing about that.
    ColumnsAndBacklog,
    /// The first column is the backlog, so a story gets there by its status.
    BacklogColumn,
    /// In the columns, and perhaps some of them only in a backlog. Jira did not
    /// tell yet.
    Unclear,
}

impl BoardKind {
    pub fn has_sprints(self) -> bool {
        self == Self::Sprints
    }

    /// Whether there surely is a backlog beside the board.
    pub fn has_backlog(self) -> bool {
        matches!(
            self,
            Self::Sprints | Self::ColumnsAndBacklog | Self::BacklogColumn
        )
    }
}

/// How to call a sprint, or for `None` where the stories without one are: a
/// board without any sprints has only one list. Two sprints with one name have their
/// IDs behind it.
pub fn list_name(sprint: Option<u64>, sprints: &[Sprint], board: BoardKind) -> String {
    let is_apart = board == BoardKind::ColumnsAndBacklog;
    let id = match sprint {
        None if board.has_sprints() || is_apart => return "the backlog".into(),
        None | Some(ON_BOARD) => return "the board".into(),
        Some(id) => id,
    };
    let sprint = sprints.iter().find(|sprint| sprint.id == id);
    sprint.map_or_else(
        || format!("sprint {id}"),
        |sprint| called(sprints, id, &sprint.name),
    )
}

/// A column of the board. It shows the stories of all its statuses, and can
/// be without any.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Column {
    pub name: String,
    pub statuses: Vec<StatusId>,
    pub limits: Limits,
}

/// How many stories a column should have. Jira never enforces this, it only
/// makes the column stand out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Limits {
    pub least: Option<u32>,
    pub most: Option<u32>,
    pub skips_sub_tasks: bool,
}

/// Something that Jira lets only some people do in a project.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Right {
    /// Into another column.
    Move,
    /// Up and down in a list.
    Rank,
    /// Into a sprint and out of it.
    Plan,
    /// To create, start and complete sprints.
    Sprints,
}

/// A right that the user surely lacks for the stories of a project. A board can
/// show those of others too.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Denied {
    pub project: String,
    pub right: Right,
}

/// How long an ordinary cancel has to end a run.
const TIME_TO_CANCEL: SignedDuration = SignedDuration::from_mins(1);

/// The state that the engine sends to the UI.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    pub revision: u64,
    pub demo: bool,
    /// Whose data from Jira this is, as far as it is known.
    pub account: Option<JiraAccount>,
    pub me: Person,
    /// The same user on GitHub, as far as that is known.
    pub github_me: Option<Person>,
    pub board: BoardKind,
    pub sprints: Vec<Sprint>,
    /// Board columns from left to right.
    pub columns: Vec<Column>,
    pub stories: Vec<Story>,
    /// Those of the user that aren't in Jira yet, or not on the board.
    pub unsaved: Vec<Unsaved>,
    /// Changes of stories that aren't in Jira yet.
    pub edits: Vec<UnsavedEdit>,
    /// Comments and logged time that Jira doesn't have, of all stories.
    pub posts: Vec<UnsentPost>,
    /// How many more there are of another account or board.
    pub elsewhere: usize,
    /// Empty as long as nobody knows.
    pub denied: Vec<Denied>,
    /// The repos that the pull requests and runs are from.
    pub repos: Vec<Repo>,
    /// The open ones, and for a while those that were merged or closed.
    pub prs: Vec<Pr>,
    pub runs: Vec<Run>,
    pub sessions: Vec<Session>,
    /// The user's shells, which only this engine knows.
    pub shells: Vec<Shell>,
    /// What agents do by themselves. `None` as long as nobody has read it.
    pub works: Option<Vec<WorkView>>,
    pub pending: Vec<StoryKey>,
    /// Those of them whose undo is half done. The rest has to wait until Jira's
    /// lists agree.
    pub putting_back: Vec<StoryKey>,
    /// Pull requests and runs that something is being done to on GitHub.
    pub under_way: Vec<ItemRef>,
    /// What was sent to GitHub and is not settled, newest first.
    pub doubts: Vec<Doubt>,
    /// How the others ended that were settled in the last day.
    pub ended: Vec<Ended>,
    /// What the user wrote for GitHub and what is not there, newest first.
    pub texts: Vec<KeptText>,
    /// The notes of reviews that the user has not sent.
    pub reviews: Vec<ReviewDraft>,
    pub cancelled: Vec<Cancelled>,
    /// One entry for each action.
    pub log: Vec<LogEntry>,
    /// When Jira last answered.
    pub synced_at: Option<Timestamp>,
    pub problems: Vec<String>,
    pub pauses: Vec<Pause>,
    /// Some of it was too long and is left out, so what is missing here can still be
    /// there.
    pub is_cut: bool,
}

/// A service that nobody asks for new data right now.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pause {
    /// Such as `Jira`.
    pub service: String,
    /// The time that the service named. `None` if it rejected the login: then
    /// only the user can end the pause.
    pub until: Option<Timestamp>,
    /// The service named a later time than `until`, but is asked again then.
    pub is_shortened: bool,
}

/// When the services last answered. This changes all the time, so it can be told
/// without the rest of a snapshot.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ages {
    pub jira: Option<Timestamp>,
    /// By the ID of the repo.
    pub repos: Vec<(String, Option<Timestamp>)>,
}

impl Snapshot {
    /// Whether nothing differs but the ages and the revision.
    pub fn shows_the_same(&self, other: &Self) -> bool {
        let mut same_time = Self {
            revision: other.revision,
            ..self.clone()
        };
        same_time.take_ages(&other.ages());
        same_time == *other
    }

    pub fn ages(&self) -> Ages {
        let repos = self.repos.iter();
        Ages {
            jira: self.synced_at,
            repos: repos
                .map(|repo| (repo.id.clone(), repo.synced_at))
                .collect(),
        }
    }

    pub fn take_ages(&mut self, ages: &Ages) {
        self.synced_at = ages.jira;
        for repo in &mut self.repos {
            let mut known = ages.repos.iter();
            if let Some((_, at)) = known.find(|(id, _)| *id == repo.id) {
                repo.synced_at = *at;
            }
        }
    }

    /// Whether an ordinary cancel didn't work, so that the user may force it.
    pub fn may_force(&self, repo: &str, run: u64, attempt: u32, now: Timestamp) -> bool {
        let is_it = |known: &&Run| known.repo == repo && known.id == run;
        let run_now = self.runs.iter().find(is_it);
        let goes_on = run_now.is_some_and(|run| run.attempt == attempt && run.state.may_go_on());
        let had_time = |cancelled: &Cancelled| {
            cancelled.repo == repo
                && cancelled.run == run
                && cancelled.attempt == attempt
                && now.duration_since(cancelled.at) >= TIME_TO_CANCEL
        };
        goes_on && self.cancelled.iter().any(had_time)
    }

    /// Whether this is about a review that the user has not given yet. A team
    /// can be answered by anybody in it, and nobody knows who that is.
    pub fn waits_for_my_review(&self, review: &Review) -> bool {
        let is_open = review.verdict == Verdict::Waiting;
        is_open && !review.is_team && self.is_me(&review.person)
    }

    /// Whether the data from Jira is not of the same account or person any more.
    /// After a logout it is nobody's.
    pub fn has_other_owner(&self, before: &Self) -> bool {
        self.account != before.account || self.me.id != before.me.id
    }

    /// Whether this is the user. Jira and GitHub have IDs of their own for the
    /// same person.
    pub fn is_me(&self, person: &Person) -> bool {
        let on_github = self.github_me.as_ref();
        self.me.id == person.id || on_github.is_some_and(|me| me.id == person.id)
    }

    /// Whether a service did not answer as it should.
    pub fn has_trouble(&self) -> bool {
        !(self.problems.is_empty() && self.pauses.is_empty())
    }

    /// `None` if the board leaves the status of the story out.
    pub fn column_of(&self, story: &Story) -> Option<usize> {
        let has_it = |column: &Column| column.statuses.contains(&story.status.id);
        self.columns.iter().position(has_it)
    }

    /// The first column of the board that has a status.
    pub fn first_column(&self) -> Option<usize> {
        let mut columns = self.columns.iter().enumerate();
        let first = columns.find(|(at, x)| Some(*at) != self.backlog_column() && has_status(x));
        first.map(|(at, _)| at)
    }

    /// The column that is the backlog and not a part of the board.
    pub fn backlog_column(&self) -> Option<usize> {
        let has_one = self.board == BoardKind::BacklogColumn && !self.columns.is_empty();
        has_one.then_some(0)
    }

    /// Whether the story is surely in the backlog.
    pub fn is_in_backlog(&self, story: &Story) -> bool {
        match self.board {
            BoardKind::Sprints | BoardKind::ColumnsAndBacklog => story.sprint.is_none(),
            BoardKind::BacklogColumn => {
                let backlog = self.backlog_column();
                backlog.is_some() && self.column_of(story) == backlog
            }
            BoardKind::Columns | BoardKind::Unclear => false,
        }
    }

    /// The project of the story, if the user surely lacks this right there.
    pub fn denies(&self, right: Right, story: &StoryKey) -> Option<&str> {
        let project = story.project()?;
        let mut denied = self.denied.iter().filter(|denied| denied.right == right);
        let denied = denied.find(|denied| denied.project == project)?;
        Some(&denied.project)
    }

    /// The project whose sprints the user surely may not change.
    pub fn denies_sprints(&self) -> Option<&str> {
        let mut denied = self.denied.iter();
        let denied = denied.find(|denied| denied.right == Right::Sprints)?;
        Some(&denied.project)
    }

    /// Whether there are sprints to create, to start and to complete here.
    pub fn can_change_sprints(&self) -> bool {
        self.board.has_sprints() && self.denies_sprints().is_none()
    }

    /// Where the stories are that somebody works on: the column with the usual name, or
    /// else the one after the first, unless that is the last one.
    pub fn column_of_work(&self) -> Option<usize> {
        let mut columns = self.columns.iter();
        let is_usual = |column: &Column| {
            let name = column.name.trim().to_lowercase();
            has_status(column) && WORK.contains(&&*name)
        };
        if let Some(found) = columns.position(is_usual) {
            return Some(found);
        }
        let (first, last) = (self.first_column()?, self.done_column()?);
        let after = self.columns.iter().skip(first + 1).position(has_status)?;
        Some(first + 1 + after).filter(|at| *at < last)
    }

    /// The last column that has a status.
    pub fn done_column(&self) -> Option<usize> {
        let last = self.columns.iter().rposition(has_status);
        last.filter(|at| Some(*at) != self.backlog_column())
    }
}

/// Names of the column with the work, in lowercase.
const WORK: [&str; 4] = ["in progress", "doing", "in development", "in arbeit"];

fn has_status(column: &Column) -> bool {
    !column.statuses.is_empty()
}

/// A line of the action log, which is kept forever. Every version has to read
/// all old entries: a new field needs `#[serde(default)]`, and no field may be
/// renamed or get another type.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogEntry {
    pub at: Timestamp,
    #[serde(deserialize_with = "actor_or_unknown")]
    pub actor: Actor,
    pub what: String,
    pub target: Option<String>,
    /// Empty until the action is finished.
    pub result: String,
    /// The same for all entries of one action, of which the last one counts.
    /// `None` if the action has only this one.
    #[serde(default)]
    pub id: Option<Uuid>,
    #[serde(default)]
    pub stage: Stage,
    /// Where the action went. In a snapshot, only if it isn't the site of now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub site: Option<String>,
}

impl LogEntry {
    /// The result of an action of which the last engine did not save the true
    /// one. The log finds these entries by this text, so a new text has to keep
    /// the old one known.
    pub const UNKNOWN: &str = "cruisectl ended before it could save the result, so it's unclear \
        whether this worked. After the next sync, the board shows what Jira says.";

    /// The same for a change on GitHub.
    pub const UNKNOWN_ON_GITHUB: &str = "cruisectl ended before it could save the result, so \
        it's unclear whether this worked. Look at it on GitHub.";

    pub fn is_unknown(&self) -> bool {
        [Self::UNKNOWN, Self::UNKNOWN_ON_GITHUB].contains(&self.result.as_str())
    }
}

/// How far the action of a log entry got.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Stage {
    /// On its way. The entry is saved before the action is sent.
    Sent,
    /// Older versions only knew this one.
    #[default]
    Finished,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Actor {
    Me,
    Engine,
    Agent(String),
}

/// Another version may know more actors. What they did must stay readable.
fn actor_or_unknown<'de, D: Deserializer<'de>>(source: D) -> Result<Actor, D::Error> {
    let actor = Value::deserialize(source)?;
    Ok(Actor::deserialize(actor).unwrap_or_else(|_| Actor::Agent("Unknown".into())))
}

#[cfg(test)]
mod tests;
