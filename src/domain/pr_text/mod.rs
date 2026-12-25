//! What the engine writes into the description of a pull request of an agent.
//!
//! Colleagues read it, and GitHub acts on it: a name can notify somebody, and a number
//! can close an issue. So whatever comes from a repo, an agent or a story stands in
//! code, where GitHub shows it as it is and does nothing.

mod accepted;
mod code;

pub use accepted::accepted;
