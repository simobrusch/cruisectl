//! The log of a pipeline run, and what made the run fail.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogLine {
    pub at: Option<Timestamp>,
    pub kind: LineKind,
    /// Without GitHub's own mark, such as `##[error]`.
    pub text: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LineKind {
    Plain,
    /// The title of the lines up to the next [`LineKind::GroupEnd`].
    Group,
    GroupEnd,
    Command,
    Debug,
    Notice,
    Warning,
    Error,
    /// GitHub's note that a part of an action starts or ends.
    Action,
    /// Our own note that lines were left out.
    Cut,
}

/// Why a job failed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Finding {
    /// The message, with a few lines around it if it comes from the log.
    pub text: Vec<String>,
    pub place: Option<FilePlace>,
    pub from: Source,
    /// `false` if it is a guess: another step failed too, or another line
    /// contradicts it. Whoever shows it has to say so.
    pub is_sure: bool,
}

/// A place in the files of the repository.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FilePlace {
    pub path: String,
    pub line: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Source {
    Annotation,
    /// The message itself is at this index of the lines that were searched.
    Log(usize),
}
