//! Lets a coding agent do one step of a work while nobody watches: what it is
//! told, and what its program writes about it.
//!
//! What an agent says can end a step, but it never proves that the work is
//! done. Only Git, the tests and GitHub show that.

mod about;
mod account;
mod claude;
mod company;
mod copy;
mod disks;
mod ending;
mod fake;
mod follow;
mod home;
mod job;
mod keeper;
mod leak;
mod lines;
pub mod live;
mod login;
mod opencode;
mod owner;
mod passed;
mod plain;
mod program;
mod refusal;
mod run;
mod runner;
#[cfg(test)]
pub(crate) mod samples;
mod start;
mod task;
mod test_run;
#[cfg(test)]
pub(crate) mod tests;
mod verdict;
mod watch;
mod words;

pub use ending::{AgentEnd, PriceBefore, PriceOf};
pub use fake::{Act, FakeRunner};
pub use home::login_command;
pub use job::{Rights, StepJob, StepLimits};
#[cfg(test)]
pub(crate) use opencode::opencode_answer;
pub use program::Sign;
pub use run::Runner;
pub use runner::{AgentPlace, StepRunner};
pub use start::Logins;
pub use test_run::{TestEnd, TestStop};
pub(crate) use words::start_of;
