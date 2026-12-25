//! Changes against a small Jira that is as strict as the real one.

mod asked;
mod batches;
mod colleagues;
mod create;
mod edit;
mod edit_blocks;
mod edit_care;
mod fields;
mod kanban;
mod limits;
mod moves;
mod pairs;
mod posts;
mod rank;
mod slow;
mod sprint_ends;
mod sprint_guards;
mod sprints;
mod take_back;
mod together;
mod undone;

use serde_json::Value;

use super::reading::Reader;
use super::*;
use crate::domain::{IssueId, Spot, Status, StatusId, StoryKey};
use crate::jira::fake::Seen;
use crate::jira::fake::data::{Data, Issue};
use crate::jira::fake::writes::{Loss, Way, way};
use crate::ports::{Ask, Jira, Moving, Place, RankMove, Refusal, SprintMove, StatusMove};

const RANK: &str = "/rest/agile/1.0/issue/rank";
const TO_DO: &str = "1";
const IN_PROGRESS: [&str; 2] = ["2", "3"];

fn key(number: u64) -> StoryKey {
    StoryKey(format!("PAY-{number}"))
}

fn id(number: u64) -> IssueId {
    IssueId((10_000 + number).to_string())
}

fn ids(statuses: &[&str]) -> Vec<StatusId> {
    statuses.iter().map(|id| StatusId((*id).into())).collect()
}

/// A move of a story that should still be in `from`.
fn to_status(number: u64, from: &str, to: &[&str]) -> StatusMove {
    StatusMove {
        id: id(number),
        key: key(number),
        expected: StatusId(from.into()),
        to: ids(to),
        via: None,
        fields: Vec::new(),
    }
}

fn named_status(id: &str, name: &str) -> Status {
    Status {
        id: StatusId(id.into()),
        name: name.into(),
    }
}

/// A rank of a story that should still be between these two.
fn to_place(
    number: u64,
    place: Place,
    sprint: Option<u64>,
    (previous, next): (Option<u64>, Option<u64>),
) -> RankMove {
    RankMove {
        id: id(number),
        key: key(number),
        place,
        expected: Spot {
            sprint,
            previous: previous.map(key),
            next: next.map(key),
        },
    }
}

/// Stories that should all be in one list.
fn to_sprint(
    numbers: impl IntoIterator<Item = u64>,
    from: Option<u64>,
    to: Option<u64>,
) -> SprintMove {
    let moving = |number| Moving {
        id: id(number),
        key: key(number),
        expected: from,
    };
    SprintMove {
        stories: numbers.into_iter().map(moving).collect(),
        to,
    }
}

fn refusal(number: u64, why: &str) -> Refusal {
    Refusal {
        key: key(number),
        why: why.into(),
    }
}

fn refused<T>(why: &str) -> Result<T, PortError> {
    Err(PortError::Refused(why.into()))
}

impl Reader {
    /// Method and path of all requests from here on.
    fn requests_since(&self, start: usize) -> Vec<String> {
        let seen = self.fake.seen().split_off(start);
        let name = |x: &Seen| format!("{} {}", x.method, x.url.path());
        seen.iter().map(name).collect()
    }

    /// The bodies of all changes that Jira got.
    fn changes(&self) -> Vec<Value> {
        let seen = self.fake.seen().into_iter();
        let changes = seen.filter(|x| x.method != "GET" && !x.url.path().ends_with("bulkfetch"));
        changes
            .map(|x| serde_json::from_slice(&x.body).expect("JSON"))
            .collect()
    }

    /// The stories of a list as Jira really has them.
    fn really(&self, sprint: Option<u64>) -> Vec<String> {
        self.fake.edit(|data| {
            let issues = data.issues.iter().filter(|x| x.sprint == sprint);
            issues.map(|x| x.key.clone()).collect()
        })
    }

    fn status_of(&self, number: u64) -> String {
        self.fake.edit(|data| {
            let status = &data.issue(number).fields["status"]["id"];
            status.as_str().expect("a status").into()
        })
    }
}
