//! What the engine writes into the description of a pull request of an agent.
//!
//! Colleagues read it, and GitHub acts on it: a name can notify somebody, and a number
//! can close an issue. So whatever comes from a repo, an agent or a story stands in
//! code, where GitHub shows it as it is and does nothing.
//!
//! A merge can make the description the message of a commit, and there it is plain text.
//! So words that would close an issue there are broken up. A name or a number can still
//! become a link.

mod accepted;
mod code;
mod confidential;
mod ours;
mod part;
mod quiet;
mod said;
mod summary;
mod template;
mod title;

pub use accepted::accepted;
pub use ours::{PartFacts, our_part};
pub use part::{PartMissing, add_part, own_part, part_hash, replace_part};
pub use summary::{SecondReview, SummaryFacts, TestsRun, summary};
pub use template::{Filled, Filling, Section, Template, TemplateAt, fill, find_template, headings};
pub use title::{TitleStory, title};
