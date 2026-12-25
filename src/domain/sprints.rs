//! Sprints that are created, started and completed, and what is still open in one.

use std::collections::HashSet;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use super::{IssueId, StoryKey};
use crate::clean::clean;

/// What Jira tells about a sprint itself. A [`Sprint`](super::Sprint) of the board
/// has less.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SprintFacts {
    pub id: u64,
    pub name: String,
    pub goal: String,
    pub state: SprintState,
    pub starts: Option<Timestamp>,
    pub ends: Option<Timestamp>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SprintState {
    Future,
    Active,
    /// For good: Jira opens no sprint again.
    Closed,
}

/// A story or a sub-task in a sprint, whether the board shows it or not.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SprintItem {
    pub id: IssueId,
    pub key: StoryKey,
    pub title: String,
    pub is_done: bool,
    pub sub_task_of: Option<StoryKey>,
    pub is_on_board: bool,
}

/// Everything in a sprint, also what the filter of the board hides.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SprintContents {
    pub sprint: SprintFacts,
    pub items: Vec<SprintItem>,
}

/// What the user has to know before a sprint ends.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SprintReport {
    pub sprint: SprintFacts,
    /// How many stories are done, wherever they are shown.
    pub done: usize,
    /// The unfinished stories of this board. The user says where they go.
    pub open: Vec<SprintItem>,
    /// Unfinished stories that this board doesn't show.
    pub elsewhere: Vec<SprintItem>,
    /// Open sub-tasks of the unfinished stories. They go wherever their story goes.
    pub sub_tasks: Vec<SprintItem>,
    /// Open sub-tasks of stories that are done. Jira ends no sprint with them, and
    /// they can't go anywhere without their story.
    pub blocking: Vec<SprintItem>,
}

impl SprintReport {
    pub fn new(contents: SprintContents) -> Self {
        let SprintContents { sprint, items } = contents;
        let (sub_tasks, stories): (Vec<_>, Vec<_>) = items
            .into_iter()
            .partition(|item| item.sub_task_of.is_some());
        let (done, open): (Vec<_>, Vec<_>) = stories.into_iter().partition(|item| item.is_done);
        let moves = |parent: &StoryKey| open.iter().any(|story| story.key == *parent);
        let sub_tasks = sub_tasks.into_iter().filter(|item| !item.is_done);
        let (sub_tasks, blocking) =
            sub_tasks.partition(|item| item.sub_task_of.as_ref().is_some_and(moves));
        let (open, elsewhere) = open.into_iter().partition(|item| item.is_on_board);
        Self {
            sprint,
            done: done.len(),
            open,
            elsewhere,
            sub_tasks,
            blocking,
        }
    }

    /// Whether the user would see the same here. The order is none of it: anybody can
    /// rank a story, and Jira promises no order for those of other boards.
    pub fn is_same(&self, other: &Self) -> bool {
        let ids = |items: &[SprintItem]| -> HashSet<IssueId> {
            items.iter().map(|item| item.id.clone()).collect()
        };
        let parts = |report: &Self| {
            [
                ids(&report.open),
                ids(&report.elsewhere),
                ids(&report.sub_tasks),
                ids(&report.blocking),
            ]
        };
        self.sprint == other.sprint && self.done == other.done && parts(self) == parts(other)
    }

    /// Whether nothing is left that would be lost from sight with the sprint.
    pub fn is_finished(&self) -> bool {
        self.left().next().is_none()
    }

    /// Everything that is still open, but for the sub-tasks that go with these.
    pub fn left(&self) -> impl Iterator<Item = &SprintItem> {
        let stories = self.open.iter().chain(&self.elsewhere);
        stories.chain(&self.blocking)
    }
}

/// Whether this is the name, as the screen shows it. Jira and people put spaces and
/// other signs where nobody sees them.
pub fn is_same_name(typed: &str, name: &str) -> bool {
    let [typed, name] = [typed, name].map(clean);
    typed.split_whitespace().eq(name.split_whitespace())
}

/// What the user wants with a sprint.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SprintRequest {
    Create {
        name: String,
        goal: String,
    },
    /// Asks for what to fill in before it starts.
    BeforeStart {
        sprint: u64,
    },
    Start {
        /// As the user saw it.
        seen: SprintFacts,
        goal: String,
        starts: Timestamp,
        ends: Timestamp,
        /// The sprints that were active when the user said yes to the question.
        agreed: Option<Vec<u64>>,
    },
    /// Asks for what is still open in it.
    BeforeEnd {
        sprint: u64,
    },
    Complete {
        /// As the user saw it.
        seen: SprintReport,
        /// Where the open stories of this board go; `None` for the backlog.
        to: Option<u64>,
        /// The name of the sprint, typed by the user.
        typed: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SprintAnswer {
    Start {
        sprint: SprintFacts,
        /// The names of the sprints that are active already.
        active: Vec<String>,
    },
    End {
        report: SprintReport,
        /// Why the user sees this again.
        note: Option<String>,
    },
    /// The question before a start, which names the sprints that are active.
    NeedsConfirmation {
        question: String,
        active: Vec<u64>,
    },
    Done(String),
    Failed(String),
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::samples::{at, sprint_facts};

    fn item(name: &str, is_done: bool, parent: Option<&str>, is_on_board: bool) -> SprintItem {
        SprintItem {
            id: IssueId(name.into()),
            key: StoryKey(name.into()),
            title: String::new(),
            is_done,
            sub_task_of: parent.map(|name| StoryKey(name.into())),
            is_on_board,
        }
    }

    fn names(items: &[SprintItem]) -> Vec<&str> {
        items.iter().map(|item| item.key.0.as_str()).collect()
    }

    #[test]
    fn open_sub_tasks_block_only_if_their_story_does_not_move() {
        let report = SprintReport::new(SprintContents {
            sprint: sprint_facts(),
            items: vec![
                item("PAY-1", true, None, true),
                item("PAY-2", false, None, true),
                item("WEB-1", false, None, false),
                item("WEB-2", true, None, false),
                item("PAY-3", false, Some("PAY-1"), true),
                item("PAY-4", true, Some("PAY-1"), true),
                item("PAY-5", false, Some("PAY-2"), true),
                item("WEB-3", false, Some("WEB-1"), false),
                // Nobody knows its story, so nobody knows where it would go.
                item("WEB-4", false, Some("WEB-9"), false),
            ],
        });

        assert_eq!(report.done, 2);
        assert_eq!(names(&report.open), ["PAY-2"]);
        assert_eq!(names(&report.elsewhere), ["WEB-1"]);
        assert_eq!(names(&report.sub_tasks), ["PAY-5", "WEB-3"]);
        assert_eq!(names(&report.blocking), ["PAY-3", "WEB-4"]);
        assert!(!report.is_finished());
        assert_eq!(report.sprint.starts, Some(at(1)));
    }

    #[test]
    fn spaces_dont_change_a_name_but_letters_do() {
        for (typed, is_same) in [
            ("Sprint 42", true),
            ("  Sprint  42 ", true),
            ("sprint 42", false),
            ("Sprint 4", false),
            ("", false),
        ] {
            assert_eq!(is_same_name(typed, "Sprint  42"), is_same, "{typed}");
        }
    }

    /// Nobody can type what the screen doesn't show.
    #[test]
    fn signs_that_nobody_sees_dont_change_a_name() {
        assert!(is_same_name("Sprint 42", "Sprint\u{a0}42\u{200b}"));
    }
}
