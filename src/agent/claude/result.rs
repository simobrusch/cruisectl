//! The event at the end of a run, and what it means.

use serde_json::Value;

use super::fault::{BAD_LOGIN, Fault, Limit, explain};
use super::{NAME, failed};
use crate::agent::words::{Words, shown};
use crate::domain::work::{LimitKind, StepEnd, Yield};

/// How a run ended, as Claude Code tells it.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Success,
    /// Its last act was to use a tool. That is only a success if the tool gave
    /// the answer that we asked for.
    Tool,
    /// There was no error, but the model didn't want to do it.
    Refused,
    /// There was no error, but the agent wasn't done.
    Cut,
    /// There was no error, but the agent did nothing.
    Idle,
    MaxTurns,
    MaxBudget,
    NoAnswer,
    /// It couldn't even begin.
    NoStart {
        again: bool,
    },
    Error,
}

pub(super) struct Outcome {
    kind: Kind,
    pub is_error: bool,
    is_crash: bool,
    /// What went wrong with the last request, in Claude Code's word for it.
    fault: Option<String>,
    pub turns: Option<u64>,
    /// Of this result alone.
    pub tokens: Option<u64>,
    /// Of the whole conversation so far.
    pub micro_dollars: Option<u64>,
    pub answer: Option<Value>,
    /// What the agent said last, or what went wrong.
    pub words: Words,
}

impl Outcome {
    pub fn read(event: &Value, fault: Option<Fault>) -> Self {
        let is_bad_login = event["api_error_status"] == 401
            || event["startup_failure_reason"] == "gateway_signin_required";
        // After a crash the numbers may be zero, whatever was used up.
        let is_crash = event["subtype"] == "error_during_execution";
        let known = |number: &u64| !(is_crash && *number == 0);
        let price = event["total_cost_usd"].as_f64().and_then(micro_dollars);
        // It can be there without a value.
        let answer = Some(&event["structured_output"]).filter(|answer| !answer.is_null());
        Self {
            kind: kind(event),
            is_error: event["is_error"] == true,
            is_crash,
            fault: if is_bad_login {
                Some(BAD_LOGIN.into())
            } else {
                fault.map(|fault| fault.kind)
            },
            turns: event["num_turns"].as_u64().filter(known),
            tokens: tokens(&event["usage"]).filter(known),
            micro_dollars: price.filter(known),
            answer: answer.map(shown),
            words: words(event),
        }
    }

    /// Whether the program ended by itself with this code, so that it saved
    /// what it had to. After an error that is 1.
    pub fn is_normal_end(&self, code: Option<i32>) -> bool {
        !self.is_crash && code == Some(i32::from(self.is_error))
    }

    pub fn judge(&self, limit: Option<Limit>, wants_answer: bool) -> StepEnd {
        match self.kind {
            Kind::Success | Kind::Tool if wants_answer && self.answer.is_none() => no_answer(),
            Kind::Tool if !wants_answer => cut(),
            Kind::Success | Kind::Tool => StepEnd::Done(Yield::Nothing),
            Kind::Refused => failed("The model refused this task", false),
            Kind::Cut => cut(),
            Kind::Idle => failed(format!("{NAME} ended without doing anything"), true),
            Kind::MaxTurns => StepEnd::Limit(LimitKind::Turns),
            Kind::MaxBudget => StepEnd::Limit(LimitKind::Price),
            Kind::NoAnswer => no_answer(),
            Kind::NoStart { .. } | Kind::Error => self.error(limit),
        }
    }

    fn error(&self, limit: Option<Limit>) -> StepEnd {
        let fault = self.fault.as_deref();
        if let Some(end) = explain(fault, &self.words.text(), limit) {
            return end;
        }
        if let Kind::NoStart { again } = self.kind {
            return failed(
                format!("{NAME} couldn't start, its own words say why"),
                again,
            );
        }
        let (why, again) = match fault {
            Some("model_not_found") => ("doesn't know the model in your settings", false),
            Some("account_on_hold") => ("can't work, because your account is on hold", false),
            Some("oauth_org_not_allowed") => ("isn't allowed for your organization", false),
            Some("invalid_request") => ("sent a request that was refused", false),
            Some("cloud_credential_error") => ("found no login for your cloud", false),
            Some("server_error" | "overloaded" | "rate_limit") => {
                ("got no answer, because its service has a problem", true)
            }
            _ => ("stopped with an error", true),
        };
        failed(format!("{NAME} {why}"), again)
    }
}

fn kind(event: &Value) -> Kind {
    match event["subtype"].as_str() {
        // It also comes with errors. Only a clear word that there was none counts.
        Some("success") if event["is_error"] == false => success(event),
        Some("error_max_turns") => Kind::MaxTurns,
        Some("error_max_budget_usd") => Kind::MaxBudget,
        Some("error_max_structured_output_retries") => Kind::NoAnswer,
        _ if event["startup_failure_reason"].is_null() => Kind::Error,
        _ => Kind::NoStart {
            // These need the network or another program for a moment.
            again: matches!(
                event["startup_failure_reason"].as_str(),
                Some(
                    "org_verify_failed"
                        | "remote_settings_required_unavailable"
                        | "org_config_required_unavailable"
                        | "worktree_unverified"
                )
            ),
        },
    }
}

/// Even without an error, the agent may not have done its work. Only what is
/// known as a good end counts, since a new version can bring other words.
fn success(event: &Value) -> Kind {
    let stop = &event["stop_reason"];
    let reason = &event["terminal_reason"];
    if stop == "refusal" {
        return Kind::Refused;
    }
    if event["num_turns"] == 0 {
        return Kind::Idle;
    }
    // Older versions don't give the reason.
    let is_complete = reason.is_null() || reason == "completed";
    if !is_complete || !event["num_turns"].is_u64() {
        return Kind::Cut;
    }
    match stop.as_str() {
        Some("end_turn" | "stop_sequence") => Kind::Success,
        Some("tool_use") => Kind::Tool,
        None if stop.is_null() => Kind::Success,
        _ => Kind::Cut,
    }
}

fn cut() -> StepEnd {
    failed(format!("{NAME} stopped before the agent was done"), true)
}

fn no_answer() -> StepEnd {
    let why = "The agent gave no answer in the form that it was asked for";
    failed(why, true)
}

/// An error has a list of texts instead of one.
fn words(event: &Value) -> Words {
    let mut words = Words::of(event["result"].as_str().unwrap_or_default());
    for error in event["errors"].as_array().into_iter().flatten() {
        words.add(error.as_str().unwrap_or_default());
    }
    words
}

/// `None` if it is no price.
fn micro_dollars(dollars: f64) -> Option<u64> {
    // Through a text, because a number can't be converted without a cast that
    // hides what doesn't fit.
    format!("{:.0}", dollars * 1e6).parse().ok()
}

/// All that went through the model in this run.
fn tokens(usage: &Value) -> Option<u64> {
    let counts = [
        "input_tokens",
        "cache_creation_input_tokens",
        "cache_read_input_tokens",
        "output_tokens",
    ]
    .map(|name| usage[name].as_u64());
    counts.into_iter().flatten().reduce(u64::saturating_add)
}
