//! The made-up sprint of a small billing team. All times count back from `now`.

mod details;
mod sessions;
mod stories;

use jiff::{SignedDuration, Timestamp, ToSpan, civil::Date, tz::TimeZone};

pub(super) use details::details;
pub(super) use sessions::sessions;

use crate::domain::{BoardKind, Column, Limits, Person, Sprint, Status, StatusId, StoryKey};
use crate::ports::JiraData;

const REPO: &str = "billing-api";
const TO_DO: &str = "To Do";
const IN_PROGRESS: &str = "In Progress";
const IN_REVIEW: &str = "In Review";
const DONE: &str = "Done";
const RELEASED: &str = "Released";
/// The columns with the names of their statuses. The last one has two.
const COLUMNS: [(&str, &[&str]); 4] = [
    (TO_DO, &[TO_DO]),
    (IN_PROGRESS, &[IN_PROGRESS]),
    (IN_REVIEW, &[IN_REVIEW]),
    (DONE, &[DONE, RELEASED]),
];
pub(super) const SPRINT: u64 = 42;
const NEXT_SPRINT: u64 = 43;

pub(super) fn jira(now: Timestamp) -> JiraData {
    JiraData {
        me: alex(),
        board: BoardKind::Sprints,
        sprints: sprints(now),
        columns: COLUMNS.map(column).to_vec(),
        stories: stories::stories(now),
        denied: Vec::new(),
    }
}

fn sprints(now: Timestamp) -> Vec<Sprint> {
    let today = now.to_zoned_datetime(TimeZone::UTC).date();
    let sprint = |id: u64, goal: &str, days: i64, active| Sprint {
        id,
        name: format!("Sprint {id}"),
        goal: goal.into(),
        ends: in_days(today, days),
        active,
    };
    vec![
        sprint(
            SPRINT,
            "Webhooks and exports customers can rely on",
            4,
            true,
        ),
        sprint(NEXT_SPRINT, "Tidy up before the next release", 18, false),
    ]
}

fn in_days(today: Date, days: i64) -> Option<Date> {
    today.checked_add(days.days()).ok()
}

/// The moment `minutes` before `now`.
pub(super) fn ago(now: Timestamp, minutes: i64) -> Timestamp {
    let span = SignedDuration::from_mins(minutes);
    now.checked_sub(span).unwrap_or(Timestamp::MIN)
}

fn column((name, statuses): (&str, &[&str])) -> Column {
    Column {
        name: name.into(),
        statuses: statuses.iter().map(|name| status(name).id).collect(),
        limits: Limits::default(),
    }
}

fn status(name: &str) -> Status {
    Status {
        id: StatusId(name.to_lowercase().replace(' ', "-")),
        name: name.into(),
    }
}

/// The demo knows all statuses, also those that no story has.
pub(super) fn status_of(id: &StatusId) -> Option<Status> {
    let names = COLUMNS.iter().flat_map(|(_, statuses)| *statuses);
    let mut statuses = names.map(|name| status(name));
    statuses.find(|status| status.id == *id)
}

pub(super) fn key(number: u32) -> StoryKey {
    StoryKey(format!("PAY-{number}"))
}

/// Whose demo this is.
pub(super) fn me() -> Person {
    alex()
}

/// Everybody who works on the stories.
pub(super) fn people() -> [Person; 4] {
    [alex(), lena(), jonas(), priya()]
}

fn alex() -> Person {
    person("alex", "Alex")
}

fn lena() -> Person {
    person("lena", "Lena")
}

fn jonas() -> Person {
    person("jonas", "Jonas")
}

fn priya() -> Person {
    person("priya", "Priya")
}

fn person(id: &str, name: &str) -> Person {
    Person {
        id: id.into(),
        name: name.into(),
    }
}
