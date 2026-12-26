//! What the engine writes into a pull request of an agent: its title and its description.
//!
//! Colleagues read it, and GitHub acts on it: a name can notify somebody, and a number
//! can close an issue. So whatever comes from a repo, an agent or a story is made harmless:
//!
//! - The title is one line, with a space between `@` and a name.
//! - The template of the repo stays as it is, but it calls nobody. An agent only gives
//!   words for its headings.
//! - Of the words of an agent, only paragraphs, lists and code are left. Whatever means
//!   something to GitHub stands in code, where it is shown as it is and does nothing.
//! - Everything else from a repo, such as the lines of a file, stands in code too.
//!
//! A merge can make the description the message of a commit, and there it is plain text.
//! So words that would close an issue there are broken up. A name or a number can still
//! become a link.
//!
//! The logins that cruisectl knows have to be taken out by whoever sends the text. Here,
//! only what looks like some secret is.

mod accepted;
mod code;
mod confidential;
mod keyless;
mod naming;
mod ours;
mod part;
mod parts;
mod private;
mod quiet;
mod reviewed;
mod said;
mod stricter;
mod summary;
mod template;
mod title;

pub use accepted::accepted;
pub use naming::{Naming, name};
pub use ours::{PartFacts, our_part};
pub use part::{PartMissing, add_part, own_part, part_hash, replace_part};
pub use parts::has_parts;
pub use private::{Places, Private, StoryNames, is_two_short_words};
pub use reviewed::{Reviewed, Shown, reviewed};
pub use stricter::stricter;
pub use summary::{Count, SecondReview, SummaryFacts, TestsRun, summary};
pub use template::{
    Filled, Filling, Section, Template, TemplateAt, choose_template, fill, find_template, headings,
};
pub use title::{TitleStory, title};
