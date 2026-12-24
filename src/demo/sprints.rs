//! The sprints of the demo: they start and end, and one has a story that the board
//! doesn't show.

use std::collections::HashMap;

use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp, civil::Date};

use super::data;
use crate::domain::{
    IssueId, Sprint, SprintContents, SprintFacts, SprintItem, SprintState, StoryKey,
};
use crate::ports::{JiraData, NewSprint, PortError, SprintStart};

/// What the board doesn't tell about its sprints.
pub(super) struct Sprints {
    times: HashMap<u64, (Timestamp, Timestamp)>,
    closed: Vec<SprintFacts>,
    /// Stories of other boards, and the sprint that they are in.
    elsewhere: Vec<(u64, SprintItem)>,
}

impl Sprints {
    pub fn new(now: Timestamp, board: &JiraData) -> Self {
        let active = board.sprints.iter().filter(|sprint| sprint.active);
        let times = active.filter_map(|sprint| {
            let starts = data::ago(now, 10 * 24 * 60);
            Some((sprint.id, (starts, noon(sprint.ends?)?)))
        });
        let logos = SprintItem {
            id: IssueId("20012".into()),
            key: StoryKey("WEB-12".into()),
            title: "Show the new card logos in the shop".into(),
            is_done: false,
            sub_task_of: None,
            is_on_board: false,
        };
        Self {
            times: times.collect(),
            closed: Vec::new(),
            elsewhere: vec![(data::SPRINT, logos)],
        }
    }

    fn facts(&self, sprint: &Sprint) -> SprintFacts {
        let times = self.times.get(&sprint.id).copied();
        let state = if sprint.active {
            SprintState::Active
        } else {
            SprintState::Future
        };
        SprintFacts {
            id: sprint.id,
            name: sprint.name.clone(),
            goal: sprint.goal.clone(),
            state,
            starts: times.map(|(starts, _)| starts),
            ends: times.map(|(_, ends)| ends),
        }
    }

    pub fn all(&self, board: &JiraData) -> Vec<SprintFacts> {
        board.sprints.iter().map(|x| self.facts(x)).collect()
    }

    pub fn find(&self, board: &JiraData, id: u64) -> Result<SprintFacts, PortError> {
        let open = self.all(board).into_iter();
        let mut all = open.chain(self.closed.iter().cloned());
        let found = all.find(|sprint| sprint.id == id);
        found.ok_or_else(|| PortError::Refused(format!("There is no sprint {id}.")))
    }

    pub fn contents(&self, board: &JiraData, id: u64) -> Result<SprintContents, PortError> {
        let done = board.columns.last();
        let mut stories: Vec<_> = board.stories.iter().collect();
        stories.sort_by_key(|story| story.rank);
        let here = stories.into_iter().filter(|story| story.sprint == Some(id));
        let items = here.map(|story| SprintItem {
            id: story.id.clone(),
            key: story.key.clone(),
            title: story.title.clone(),
            is_done: done.is_some_and(|column| column.statuses.contains(&story.status.id)),
            sub_task_of: story.sub_task_of.clone(),
            is_on_board: true,
        });
        let elsewhere = self.elsewhere.iter().filter(|(sprint, _)| *sprint == id);
        Ok(SprintContents {
            sprint: self.find(board, id)?,
            items: items.chain(elsewhere.map(|(_, x)| x.clone())).collect(),
        })
    }

    pub fn let_go(&mut self, sprint: u64, stories: &[IssueId]) -> Vec<IssueId> {
        let is_here = |id: &IssueId| {
            let mut all = self.elsewhere.iter();
            all.any(|(place, item)| *place == sprint && item.id == *id)
        };
        let refused = stories.iter().filter(|id| !is_here(id)).cloned().collect();
        self.elsewhere
            .retain(|(place, item)| *place != sprint || !stories.contains(&item.id));
        refused
    }

    pub fn start(&mut self, board: &mut JiraData, start: &SprintStart) -> Result<(), PortError> {
        let expected = &start.expected;
        if self.find(board, expected.id)? != *expected {
            return Err(changed(expected));
        }
        self.times.insert(expected.id, (start.starts, start.ends));
        for sprint in board.sprints.iter_mut().filter(|x| x.id == expected.id) {
            sprint.active = true;
            sprint.goal.clone_from(&start.goal);
            sprint.ends = Some(TimeZone::UTC.to_datetime(start.ends).date());
        }
        // Jira names the active ones first.
        board.sprints.sort_by_key(|sprint| !sprint.active);
        Ok(())
    }

    /// Its stories leave the board with it.
    pub fn close(&mut self, board: &mut JiraData, sprint: &SprintFacts) -> Result<(), PortError> {
        let now = self.find(board, sprint.id)?;
        if now.state != SprintState::Active || now.name != sprint.name {
            return Err(changed(sprint));
        }
        self.closed.push(SprintFacts {
            state: SprintState::Closed,
            ..now
        });
        board.sprints.retain(|x| x.id != sprint.id);
        board.stories.retain(|x| x.sprint != Some(sprint.id));
        Ok(())
    }

    pub fn create(&self, board: &mut JiraData, new: &NewSprint) {
        let closed = self.closed.iter().map(|sprint| sprint.id);
        let ids = board.sprints.iter().map(|sprint| sprint.id).chain(closed);
        let id = ids.max().unwrap_or_default() + 1;
        board.sprints.push(Sprint {
            id,
            name: new.name.clone(),
            goal: new.goal.clone(),
            ends: None,
            active: false,
        });
    }
}

fn changed(sprint: &SprintFacts) -> PortError {
    let name = &sprint.name;
    PortError::Refused(format!(
        "Somebody changed {name} in the meantime. Look at it again."
    ))
}

fn noon(day: Date) -> Option<Timestamp> {
    let midnight = TimeZone::UTC.to_timestamp(day.at(0, 0, 0, 0)).ok()?;
    midnight.checked_add(SignedDuration::from_hours(12)).ok()
}
