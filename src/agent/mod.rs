//! Lets a coding agent do one step of a work while nobody watches: what it is
//! told, and what its program writes about it.
//!
//! What an agent says can end a step, but it never proves that the work is
//! done. Only Git, the tests and GitHub show that.

#[cfg_attr(not(test), expect(dead_code, reason = "Nothing starts it yet."))]
mod claude;
mod ending;
mod fake;
mod job;
#[cfg_attr(not(test), expect(dead_code, reason = "Nothing reads a program yet."))]
mod lines;
#[cfg_attr(not(test), expect(dead_code, reason = "Nothing uses a program yet."))]
mod program;
mod runner;
#[cfg(test)]
pub(crate) mod samples;
// The oldest Rust that we support sees no dead code here, so nothing to expect.
#[cfg_attr(not(test), allow(dead_code, reason = "Only a program needs it."))]
mod words;

pub use ending::{AgentEnd, PriceBefore};
pub use fake::{Act, FakeRunner};
pub use job::{Rights, StepJob, StepLimits};
pub use program::Sign;
pub use runner::{AgentPlace, StepRunner};
