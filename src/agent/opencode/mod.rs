//! `OpenCode` 2, with a key of the user for one service.
//!
//! It never says with which tools and servers it runs, so that can't be checked at the
//! start: a tool that we didn't allow is only noticed once it was used. It also has no
//! limit for the price, and at its limit for the turns it ends as if all was done. So
//! we count both.

mod answer;
mod command;
mod events;
mod fault;
mod home;
mod key;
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
pub(super) use home::{StepHome, login_command, tidy_up};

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
    /// The same as it came, to find the answer in it.
    last_text: String,
    tokens: Option<u64>,
    micro_dollars: Option<u64>,
    /// Some turn has no known price.
    is_price_open: bool,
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
            strange: None,
            over: None,
            fault: None,
            refused: Vec::new(),
            words: Words::default(),
            last_words: Words::default(),
            last_text: String::new(),
            tokens: None,
            micro_dollars: None,
            is_price_open: false,
        })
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
        if self.shape.is_some() && answer.is_none() {
            let why = "The agent gave no answer in the form that it was asked for";
            return failed(why, true);
        }
        StepEnd::Done(Yield::Nothing)
    }

    fn spent(&self, took: Duration) -> Spent {
        let is_complete = !self.is_price_open && self.ended_turns == self.turns;
        Spent {
            seconds: took.as_secs(),
            turns: self.has_answered.then_some(self.turns),
            tokens: self.tokens,
            micro_dollars: self.micro_dollars,
            is_price_complete: is_complete && self.micro_dollars.is_some(),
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
        let answer = shape.and_then(|shape| answer::find(&self.last_text, shape));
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
        AgentEnd {
            answer: answer.filter(|_| matches!(end, StepEnd::Done(_))),
            words,
            refused: self.refused.clone(),
            spent: self.spent(took),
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

#[cfg(test)]
mod tests;
