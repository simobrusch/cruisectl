//! What `OpenCode` says when something went wrong.

use jiff::{SignedDuration, Timestamp};
use serde_json::Value;

use super::{NAME, failed};
use crate::agent::Sign;
use crate::agent::words::Words;
use crate::ai;
use crate::domain::work::StepEnd;

/// No limit lasts longer. An agent can write lines like those of its program, and that
/// may not stop a work for years.
const MOST_WAIT: SignedDuration = SignedDuration::from_hours(8 * 24);

pub(super) struct Fault {
    kind: Kind,
    /// When it is over, if the service says so.
    until: Option<Timestamp>,
    /// `OpenCode`'s own ones, safe to show.
    pub words: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Login,
    /// The service doesn't answer any more for a while, or before somebody pays.
    Limit,
    Other {
        why: &'static str,
        again: bool,
    },
}

impl Fault {
    pub fn read(error: &Value, now: Timestamp) -> Self {
        let message = error["message"].as_str().unwrap_or_default();
        let wait = error["retryAfterMs"].as_i64().filter(|wait| *wait > 0);
        let wait = wait.map(SignedDuration::from_millis);
        let until = wait.filter(|wait| *wait <= MOST_WAIT);
        Self {
            kind: kind(error["type"].as_str().unwrap_or_default(), message),
            until: until.and_then(|wait| now.checked_add(wait).ok()),
            words: Words::of(message).text(),
        }
    }

    pub fn sign(&self) -> Sign {
        match self.kind {
            Kind::Limit => Sign::Limit { until: self.until },
            Kind::Login | Kind::Other { .. } => Sign::Alive,
        }
    }

    pub fn end(&self) -> StepEnd {
        match self.kind {
            Kind::Login => StepEnd::Login(ai::Program::OpenCode.login_command().into()),
            Kind::Limit => StepEnd::UsageLimit { until: self.until },
            Kind::Other { why, again } => failed(format!("{NAME} {why}"), again),
        }
    }
}

fn kind(name: &str, message: &str) -> Kind {
    let (why, again) = match name {
        "provider.auth" => return Kind::Login,
        // It has tried for a while already when it says the first one.
        "provider.rate-limit"
        | "provider.quota"
        | "provider.budget-limit"
        | "provider.model-budget-limit"
        | "provider.go-limit"
        | "provider.free-limit"
        | "provider.chatgpt-workspace-limit" => return Kind::Limit,
        "provider.go-active" | "provider.go-access" => {
            ("can't use the model in your settings with your plan", false)
        }
        "provider.invalid-request" => ("sent a request that was refused", false),
        "provider.content-filter" => ("got no answer, because the model refused this task", false),
        "provider.no-route" | "provider.unsupported-operation" => {
            ("can't use the model in your settings", false)
        }
        "provider.internal"
        | "provider.unknown"
        | "provider.invalid-output"
        | "provider.timeout"
        | "provider.transport" => ("got no answer, because its service has a problem", true),
        "output-limit" => ("stopped before the agent was done", true),
        _ if ["Model not found", "Model unavailable"]
            .iter()
            .any(|start| message.starts_with(start)) =>
        {
            ("doesn't know the model in your settings", false)
        }
        _ => ("stopped with an error", true),
    };
    Kind::Other { why, again }
}
