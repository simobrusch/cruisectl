//! The made-up sprint of a small billing team. All times count back from `now`.

mod diffs;
mod prs;
mod runs;
mod sessions;
mod stories;

use jiff::{SignedDuration, Timestamp, ToSpan, civil::Date, tz::TimeZone};

pub(super) use prs::prs;
pub(super) use sessions::sessions;

use crate::domain::{Person, Sprint, StoryKey};
use crate::ports::{GitHubData, JiraData};

const REPO: &str = "billing-api";
const COLUMNS: [&str; 4] = ["To Do", "In Progress", "In Review", "Done"];
const TO_DO: &str = COLUMNS[0];
const IN_PROGRESS: &str = COLUMNS[1];
const IN_REVIEW: &str = COLUMNS[2];
const DONE: &str = COLUMNS[3];
const SPRINT: u64 = 42;
const NEXT_SPRINT: u64 = 43;

pub(super) fn jira(now: Timestamp) -> JiraData {
    JiraData {
        me: alex(),
        sprints: sprints(now),
        columns: COLUMNS.map(String::from).to_vec(),
        stories: stories::stories(now),
    }
}

pub(super) fn github(now: Timestamp) -> GitHubData {
    GitHubData {
        prs: prs(now),
        runs: runs::runs(now),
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
fn ago(now: Timestamp, minutes: i64) -> Timestamp {
    let span = SignedDuration::from_mins(minutes);
    now.checked_sub(span).unwrap_or(Timestamp::MIN)
}

fn key(number: u32) -> StoryKey {
    StoryKey(format!("PAY-{number}"))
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
