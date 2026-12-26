//! `OpenCode` 2, with a key of the user for one service.
//!
//! It never says with which tools and servers it runs, so that can't be checked at the
//! start: a tool that we didn't allow is only noticed once it was used. It also has no
//! limit for the price, and at its limit for the turns it ends as if all was done. So
//! we count both. When a conversation gets too long, it lets the model sum it up and says
//! nothing about the price of that. So we ask for the price of the whole conversation
//! before and after a step.

mod answer;
mod command;
mod events;
mod fault;
mod home;
mod key;
mod session;
mod start;

use std::path::Path;
use std::time::Duration;

use jiff::Timestamp;
use serde_json::Value;

use super::ending::micro_dollars;
use super::live::open_code::PROVIDERS;
use super::program::{Call, Program};
use super::words::{Words, identifier};
use super::{AgentEnd, PriceOf, Rights, Sign, StepJob};
use crate::domain::work::{LimitKind, Spent, StepEnd, Yield};
use fault::Fault;
pub(super) use home::{login_command, tidy_up};
use session::Total;
pub(super) use start::OpenStep;

const NAME: &str = "OpenCode";
/// Has no key, and nobody knows what else its login may do.
const WITHOUT_KEY: &str = "github-copilot";
/// In bytes, for the name of a service.
const MOST_NAME: usize = 24;

/// Who runs the model.
#[derive(Clone, Copy)]
struct Service {
    name: &'static str,
    hosts: &'static [&'static str],
}

/// What a step has used up as its conversation says it, with the summaries.
#[derive(Clone, Copy)]
pub(super) enum Count {
    Unknown,
    /// It may have paid for something that it could not save any more.
    AtLeast(Total),
    All(Total),
}

/// Reads what one run of `OpenCode` writes, and remembers what its end needs.
pub(crate) struct OpenCode {
    now: fn() -> Timestamp,
    rights: Rights,
    service: Service,
    model: String,
    /// The JSON Schema of the answer, if there has to be one.
    shape: Option<Value>,
    most_turns: u64,
    most_micro_dollars: Option<u64>,
    /// The message of the turn that runs, or the last one.
    turn: Option<String>,
    turns: u64,
    ended_turns: u64,
    /// The agent has said or done something, so the conversation exists.
    has_answered: bool,
    /// How the last turn ended, unless something came after it.
    reason: Option<String>,
    /// A line that nobody can read came after the last turn.
    is_unreadable: bool,
    /// The agent is done, but this still runs.
    waits_for: Option<String>,
    /// How it runs in another way than we asked for.
    strange: Option<String>,
    /// The limit that we hold ourselves.
    over: Option<LimitKind>,
    /// What went wrong, unless the agent went on since.
    fault: Option<Fault>,
    refused: Vec<String>,
    /// All that the agent said.
    words: Words,
    /// Only in the last turn.
    last_words: Words,
    /// The same as it came, to find the answer in it. `None` if a part of it got lost.
    last_text: Option<String>,
    tokens: Option<u64>,
    micro_dollars: Option<u64>,
    /// Some turn has no known price.
    is_price_open: bool,
    count: Count,
}

impl OpenCode {
    /// The reason has the form of the one in [`StepEnd::Failed`].
    pub fn new(job: &StepJob) -> Result<Self, String> {
        let model = job.choice.model.clone();
        let model = model.ok_or_else(|| format!("The settings name no model for {NAME}"))?;
        let provider = match model.split_once('/') {
            Some((provider, name)) if !name.is_empty() => provider,
            _ => {
                let why = "The model in the settings has no service before it, as in openai/gpt-5";
                return Err(why.into());
            }
        };
        let service = service(provider)?;
        let dollars = job.limits.dollars;
        Ok(Self {
            now: Timestamp::now,
            rights: job.rights,
            service,
            model,
            shape: job.shape.clone(),
            // Zero could mean that there is no limit.
            most_turns: job.limits.turns.max(1).into(),
            // One that is no price allows nothing.
            most_micro_dollars: dollars.map(|most| micro_dollars(most).unwrap_or(0)),
            turn: None,
            turns: 0,
            ended_turns: 0,
            has_answered: false,
            reason: None,
            is_unreadable: false,
            waits_for: None,
            strange: None,
            over: None,
            fault: None,
            refused: Vec::new(),
            words: Words::default(),
            last_words: Words::default(),
            last_text: Some(String::new()),
            tokens: None,
            micro_dollars: None,
            is_price_open: false,
            count: Count::Unknown,
        })
    }

    /// What the whole step has used up, once nothing of it runs any more.
    pub fn count(&mut self, count: Count) {
        self.count = count;
    }

    fn step_end(&self, code: Option<i32>, answer: Option<&Value>) -> StepEnd {
        if let Some(why) = &self.strange {
            return failed(why.clone(), false);
        }
        if let Some(limit) = self.over {
            return StepEnd::Limit(limit);
        }
        if let Some(fault) = &self.fault {
            return fault.end();
        }
        let with_code = code
            .map(|code| format!(" (exit code {code})"))
            .unwrap_or_default();
        match self.reason.as_deref() {
            Some("stop") => {}
            Some("content-filter") => return failed("The model refused this task", false),
            Some(_) => return failed(format!("{NAME} stopped before the agent was done"), true),
            None if self.is_unreadable => {
                let why = format!(
                    "{NAME} wrote a line that cruisectl can't read, and then no result{with_code}"
                );
                return failed(why, true);
            }
            None => {
                return failed(format!("{NAME} stopped without a result{with_code}"), true);
            }
        }
        if !self.has_answered {
            return failed(format!("{NAME} ended without doing anything"), true);
        }
        if code != Some(0) {
            let why = format!("{NAME} gave a result, but then failed{with_code}");
            return failed(why, true);
        }
        if self.shape.is_some() && self.last_text.is_none() {
            return failed("A part of the agent's answer could not be read", true);
        }
        if self.shape.is_some() && answer.is_none() {
            let why = "The agent gave no answer in the form that it was asked for";
            return failed(why, true);
        }
        StepEnd::Done(Yield::Nothing)
    }

    fn spent(&self, code: Option<i32>, took: Duration) -> Spent {
        let (total, is_all) = match self.count {
            Count::Unknown => (None, false),
            Count::AtLeast(total) => (Some(total), false),
            Count::All(total) => (Some(total), true),
        };
        let all = total.and_then(|total| micro_dollars(total.dollars));
        // It says zero if it doesn't know the price of the model.
        let all = all.filter(|all| *all > 0 || self.micro_dollars.is_some());
        // Each turn was rounded.
        let has_all = |all: u64| all.saturating_add(self.turns) >= self.micro_dollars.unwrap_or(0);
        let is_complete = !self.is_price_open
            && is_all
            // The same if a signal ended it, which a shell tells by such a code.
            && code.is_some_and(|code| code < 128)
            && self.ended_turns == self.turns
            && all.is_some_and(has_all);
        let tokens = total.map(|total| total.tokens);
        Spent {
            seconds: took.as_secs(),
            turns: self.has_answered.then_some(self.turns),
            tokens: self.tokens.max(tokens.filter(|tokens| *tokens > 0)),
            micro_dollars: self.micro_dollars.max(all),
            is_price_complete: is_complete,
        }
    }
}

impl Program for OpenCode {
    fn command(&self, job: &StepJob, home: &Path) -> Call {
        command::command(self, job, home)
    }

    fn read(&mut self, line: &[u8]) -> Vec<Sign> {
        events::read(self, line)
    }

    fn end(&self, code: Option<i32>, took: Duration) -> AgentEnd {
        let shape = self.shape.as_ref();
        let answer = shape.zip(self.last_text.as_ref());
        let answer = answer.and_then(|(shape, text)| answer::find(text, shape));
        let end = self.step_end(code, answer.as_ref());
        let said = if self.last_words.is_empty() {
            &self.words
        } else {
            &self.last_words
        };
        let words = match (&self.strange, &self.fault) {
            (Some(why), _) => events::advice(why),
            (None, Some(fault)) if self.over.is_none() => fault.words.clone(),
            _ => said.text(),
        };
        let words = match &self.waits_for {
            Some(title) if code != Some(0) => format!(
                "The agent was done, but {NAME} went on waiting for something that the agent had \
                 left running: {title}\n\n{words}"
            ),
            _ => words,
        };
        AgentEnd {
            answer: answer.filter(|_| matches!(end, StepEnd::Done(_))),
            words,
            refused: self.refused.clone(),
            spent: self.spent(code, took),
            price_of: PriceOf::Step,
            ..AgentEnd::only(end)
        }
    }

    /// It would silently begin a new one. So we look for ourselves, before the start.
    fn has_lost(&self, _errors: &str) -> bool {
        false
    }
}

fn service(provider: &str) -> Result<Service, String> {
    let known = || PROVIDERS.iter().filter(|(name, _)| *name != WITHOUT_KEY);
    if let Some((name, hosts)) = known().find(|(name, _)| *name == provider) {
        return Ok(Service { name, hosts });
    }
    let names: Vec<_> = known().map(|(name, _)| *name).collect();
    let provider = identifier(provider, MOST_NAME);
    Err(format!(
        "{NAME} can't use {provider} for agents, only {}",
        names.join(", ")
    ))
}

fn failed(why: impl Into<String>, again: bool) -> StepEnd {
    let why = why.into();
    StepEnd::Failed { why, again }
}

/// The answer in this last message, for the tests of those who make the forms.
#[cfg(test)]
pub(crate) fn opencode_answer(text: &str, shape: &Value) -> Option<Value> {
    answer::find(text, shape)
}

#[cfg(test)]
mod tests;
