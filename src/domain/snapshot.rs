//! Everything the engine knows at one moment.

use jiff::{Timestamp, civil::Date};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use uuid::Uuid;

use super::{JiraAccount, Person, Pr, Run, Session, Shell, StatusId, Story, StoryKey, Unsaved};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sprint {
    pub id: u64,
    pub name: String,
    pub goal: String,
    /// The last day, as a date in UTC.
    pub ends: Option<Date>,
    pub active: bool,
}

/// Where a board has its stories.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum BoardKind {
    /// In sprints and in a backlog.
    #[default]
    Sprints,
    /// All of them are in the columns, as on a Kanban board.
    Columns,
    /// In the columns, and some of them only in a backlog. Which ones is not
    /// known.
    ColumnsAndBacklog,
}

impl BoardKind {
    pub fn has_sprints(self) -> bool {
        self == Self::Sprints
    }
}

/// How to call a sprint, or for `None` where the stories without one are: a
/// board without any sprints has only one list.
pub fn list_name(sprint: Option<u64>, sprints: &[Sprint], board: BoardKind) -> String {
    let Some(id) = sprint else {
        let name = if board.has_sprints() {
            "backlog"
        } else {
            "board"
        };
        return format!("the {name}");
    };
    let sprint = sprints.iter().find(|sprint| sprint.id == id);
    sprint.map_or_else(|| format!("sprint {id}"), |sprint| sprint.name.clone())
}

/// A column of the board. It shows the stories of all its statuses, and can
/// be without any.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Column {
    pub name: String,
    pub statuses: Vec<StatusId>,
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
}

/// A right that the user surely lacks for the stories of a project. A board can
/// show those of others too.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Denied {
    pub project: String,
    pub right: Right,
}

/// The state that the engine sends to the UI.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    pub revision: u64,
    pub demo: bool,
    /// Whose data from Jira this is, as far as it is known.
    pub account: Option<JiraAccount>,
    pub me: Person,
    pub board: BoardKind,
    pub sprints: Vec<Sprint>,
    /// Board columns from left to right.
    pub columns: Vec<Column>,
    pub stories: Vec<Story>,
    /// Those of the user that aren't in Jira yet, or not on the board.
    pub unsaved: Vec<Unsaved>,
    /// How many more there are of another account or board.
    pub elsewhere: usize,
    /// Empty as long as nobody knows.
    pub denied: Vec<Denied>,
    pub prs: Vec<Pr>,
    pub runs: Vec<Run>,
    pub sessions: Vec<Session>,
    /// The user's shells, which only this engine knows.
    pub shells: Vec<Shell>,
    pub pending: Vec<StoryKey>,
    /// Those of them whose undo is half done. The rest has to wait until Jira's
    /// lists agree.
    pub putting_back: Vec<StoryKey>,
    /// One entry for each action.
    pub log: Vec<LogEntry>,
    /// When Jira last answered.
    pub synced_at: Option<Timestamp>,
    pub problems: Vec<String>,
    pub pauses: Vec<Pause>,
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

impl Snapshot {
    /// Whether nothing differs but the age and the revision.
    pub fn shows_the_same(&self, other: &Self) -> bool {
        let same_time = Self {
            revision: other.revision,
            synced_at: other.synced_at,
            ..self.clone()
        };
        same_time == *other
    }

    /// Whether the data from Jira is not of the same account or person any more.
    /// After a logout it is nobody's.
    pub fn has_other_owner(&self, before: &Self) -> bool {
        self.account != before.account || self.me.id != before.me.id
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

    /// The first column that has a status.
    pub fn first_column(&self) -> Option<usize> {
        self.columns.iter().position(has_status)
    }

    /// The project of the story, if the user surely lacks this right there.
    pub fn denies(&self, right: Right, story: &StoryKey) -> Option<&str> {
        let (project, _) = story.0.rsplit_once('-')?;
        let mut denied = self.denied.iter().filter(|denied| denied.right == right);
        let denied = denied.find(|denied| denied.project == project)?;
        Some(&denied.project)
    }

    /// The last column that has a status.
    pub fn done_column(&self) -> Option<usize> {
        self.columns.iter().rposition(has_status)
    }
}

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

    pub fn is_unknown(&self) -> bool {
        self.result == Self::UNKNOWN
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
mod tests {
    use crate::domain::fixtures::*;
    use crate::domain::samples::{column, pause};
    use crate::domain::*;

    fn sprint() -> Sprint {
        Sprint {
            id: 1,
            name: "Sprint 1".into(),
            goal: "Cards".into(),
            ends: Some(jiff::civil::date(2026, 12, 31)),
            active: true,
        }
    }

    fn reviewed_pr() -> Pr {
        let file = FileChange {
            path: "src/card.rs".into(),
            added: 2,
            removed: 1,
            patch: "+a".into(),
        };
        Pr {
            reviewers: vec![review(jonas(), 3)],
            files: vec![file],
            ..pr(1)
        }
    }

    fn built_run() -> Run {
        let job = Job {
            name: "build".into(),
            state: RunState::Passed,
            seconds: Some(40),
        };
        Run {
            jobs: vec![job],
            ..run(1, RunState::Queued)
        }
    }

    fn log_entry() -> LogEntry {
        LogEntry {
            at: at(5),
            actor: Actor::Agent("claude".into()),
            what: "opened a pull request".into(),
            target: None,
            result: "ok".into(),
            id: None,
            stage: Stage::Finished,
            site: None,
        }
    }

    #[test]
    fn a_snapshot_survives_serialization() {
        let story = Story {
            comments: vec![comment(lena(), 2)],
            readiness: Readiness::TooBig("split it".into()),
            ..story("PAY-1")
        };
        let asking = SessionState::Waiting(Why::asks("Which?"));
        let original = Snapshot {
            sprints: vec![sprint()],
            stories: vec![story],
            denied: vec![Denied {
                project: "PAY".into(),
                right: Right::Plan,
            }],
            prs: vec![reviewed_pr()],
            runs: vec![built_run()],
            sessions: vec![session("PAY-1", asking, 4)],
            pending: vec![key("PAY-1")],
            log: vec![log_entry()],
            synced_at: Some(at(6)),
            problems: vec!["GitHub is slow".into()],
            pauses: vec![pause(Some(at(9)))],
            ..snapshot()
        };

        let json = serde_json::to_string(&original).expect("should serialize");
        let copy: Snapshot = serde_json::from_str(&json).expect("should deserialize");

        assert_eq!(copy, original);
    }

    fn board(columns: Vec<Column>, status: &str) -> (Snapshot, Story) {
        let story = Story {
            status: samples::status(status),
            ..story("PAY-1")
        };
        let stories = vec![story.clone()];
        let board = Snapshot {
            columns,
            stories,
            ..snapshot()
        };
        (board, story)
    }

    #[test]
    fn a_column_holds_stories_of_all_its_statuses() {
        let columns = vec![
            column("Open", &["To Do"]),
            column("Doing", &["Coding", "Blocked"]),
        ];

        for (status, expected) in [("To Do", 0), ("Coding", 1), ("Blocked", 1)] {
            let (board, story) = board(columns.clone(), status);
            assert_eq!(board.column_of(&story), Some(expected), "{status}");
        }
        // The name of a column says nothing about its statuses.
        let (board, story) = board(columns, "Doing");
        assert_eq!(board.column_of(&story), None);
    }

    #[test]
    fn done_is_the_last_column_with_a_status() {
        let columns = vec![
            column("Archive", &[]),
            column("Open", &["To Do"]),
            column("Closed", &["Done"]),
            column("Someday", &[]),
        ];

        let (board, story) = board(columns, "Done");

        assert_eq!(board.done_column(), Some(2));
        assert!(is_done(&board, &story));
        let (board, story) = self::board(board.columns, "To Do");
        assert!(is_unstarted(&board, &story) && !is_done(&board, &story));
        let (board, story) = self::board(vec![column("Open", &[])], "To Do");
        assert_eq!(board.done_column(), None);
        assert!(!is_done(&board, &story));
    }

    #[test]
    fn a_list_has_a_name_on_every_board() {
        let sprints = [samples::sprint()];

        let name = |sprint| list_name(sprint, &sprints, BoardKind::Sprints);

        assert_eq!(name(None), "the backlog");
        assert_eq!(name(Some(1)), "Sprint 1");
        assert_eq!(name(Some(7)), "sprint 7");
        assert_eq!(list_name(None, &[], BoardKind::Sprints), "the backlog");
        for board in [BoardKind::Columns, BoardKind::ColumnsAndBacklog] {
            assert_eq!(list_name(None, &[], board), "the board");
        }
    }

    #[test]
    fn keys_display_as_people_write_them() {
        assert_eq!(key("PAY-1").to_string(), "PAY-1");
        assert_eq!(pr_id(12).to_string(), "shop/pay#12");
    }
}
