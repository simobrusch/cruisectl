//! Everything the engine knows at one moment.

use jiff::{Timestamp, civil::Date};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use super::{Person, Pr, Run, Session, Story, StoryKey};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sprint {
    pub id: u64,
    pub name: String,
    pub goal: String,
    /// The last day, as a date in UTC.
    pub ends: Option<Date>,
    pub active: bool,
}

/// The state that the engine sends to the UI.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    pub revision: u64,
    pub demo: bool,
    pub me: Person,
    pub sprints: Vec<Sprint>,
    /// Board columns from left to right: the first is to do, the last is done.
    pub columns: Vec<String>,
    pub stories: Vec<Story>,
    pub prs: Vec<Pr>,
    pub runs: Vec<Run>,
    pub sessions: Vec<Session>,
    pub pending: Vec<StoryKey>,
    pub log: Vec<LogEntry>,
    pub synced_at: Option<Timestamp>,
    pub problems: Vec<String>,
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
    pub result: String,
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
        }
    }

    #[test]
    fn a_snapshot_survives_serialization() {
        let story = Story {
            comments: vec![comment(lena(), 2)],
            readiness: Readiness::TooBig("split it".into()),
            ..story("PAY-1")
        };
        let asking = SessionState::Asking("Which?".into());
        let original = Snapshot {
            sprints: vec![sprint()],
            stories: vec![story],
            prs: vec![reviewed_pr()],
            runs: vec![built_run()],
            sessions: vec![session("PAY-1", asking, 4)],
            pending: vec![key("PAY-1")],
            log: vec![log_entry()],
            synced_at: Some(at(6)),
            problems: vec!["GitHub is slow".into()],
            ..snapshot()
        };

        let json = serde_json::to_string(&original).expect("should serialize");
        let copy: Snapshot = serde_json::from_str(&json).expect("should deserialize");

        assert_eq!(copy, original);
    }

    #[test]
    fn keys_display_as_people_write_them() {
        assert_eq!(key("PAY-1").to_string(), "PAY-1");
        assert_eq!(pr_id(12).to_string(), "shop/pay#12");
    }
}
