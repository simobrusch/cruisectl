//! Why an agent can't start in a terminal, in words for the user.

use std::path::PathBuf;

use crate::ai::{AiError, Program};
use crate::clean::clean;

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum LiveError {
    /// Something is wrong with the chosen program or model.
    #[error(transparent)]
    Choice(#[from] AiError),
    /// So nobody can say what an agent could do with it.
    #[error(
        "{} can't work in a terminal of cruisectl yet: an agent could use its login on GitHub, and \
         it isn't known for what. Choose another AI program.",
        .0.name()
    )]
    UnknownRights(Program),
    /// It has this name.
    #[error("{0} can't work in a terminal of cruisectl yet. Choose another AI program.")]
    NotYet(String),
    #[error(
        "{} is set to use another service, in {setting}. An agent in a terminal can only use the \
         program's own one so far. Choose another AI program, or remove that setting.",
        program.name()
    )]
    OtherService { program: Program, setting: String },
    #[error(
        "cruisectl doesn't know which servers OpenCode needs for {provider}, so an agent could \
         not reach them. Choose a model of {known}."
    )]
    UnknownProvider {
        provider: String,
        /// The ones that work.
        known: String,
    },
    #[error(
        "The folder {} can't be used for an agent: AI programs would read {odd:?} in its name in \
         another way. Rename it, or choose another folder.",
        clean(&folder.display().to_string())
    )]
    OddFolder { folder: PathBuf, odd: char },
    #[error(
        "The folder {:?} can't be used for an agent. Set it to a full path that begins with / and \
         has no .. in it.",
        clean(&folder.display().to_string())
    )]
    PartOfPath { folder: PathBuf },
    #[error(
        "The instructions and the story are too long for an agent ({size} KiB, at most {most} \
         KiB). Shorten the instructions, or the description of the story in Jira."
    )]
    LargeTask { size: usize, most: usize },
}
