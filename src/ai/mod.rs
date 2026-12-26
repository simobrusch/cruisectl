//! Asks an AI program that the user already has for one answer as JSON. There
//! is no conversation, and the program gets no tools.

mod address;
mod claude;
mod copilot;
mod environment;
mod error;
mod events;
mod folder;
mod group;
mod open_code;
mod open_code_settings;
mod process;
mod programs;
mod prompt;
mod run;
mod services;
mod shape;
mod status;
mod story;
mod suggest;
mod talk;
mod tidy;
mod user_settings;
mod version;

#[cfg(test)]
pub(crate) mod tests;

use std::ffi::OsString;
use std::fmt;
use std::path::PathBuf;
use std::time::Duration;

use serde_json::Value;

pub use environment::Environment;
pub use error::AiError;
pub(crate) use events::objects_in;
pub use programs::Programs;
pub(crate) use prompt::{quote, with_texts};
pub(crate) use run::is_model;
pub use run::run;
pub use services::Service;
pub use shape::{Field, Shape};
pub use status::{Login, Status, status};
pub use story::{BadStory, StoryAsk, WrittenStory, read_raw, read_story, story_job};
pub use suggest::{Backlog, BadIdeas, Known, Whole, ideas_job, read_ideas};
pub(crate) use version::Version;

/// An AI program that cruisectl can ask, the default first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Program {
    Claude,
    Copilot,
    OpenCode,
}

impl Program {
    pub const ALL: [Self; 3] = [Self::Claude, Self::Copilot, Self::OpenCode];

    pub fn name(self) -> &'static str {
        match self {
            Self::Claude => "Claude Code",
            Self::Copilot => "GitHub Copilot CLI",
            Self::OpenCode => "OpenCode",
        }
    }

    /// What it is called in a terminal.
    pub fn command(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Copilot => "copilot",
            Self::OpenCode => "opencode",
        }
    }

    pub fn login_command(self) -> &'static str {
        match self {
            Self::Claude => "claude auth login",
            Self::Copilot => "copilot login",
            Self::OpenCode => "opencode auth login",
        }
    }

    /// Which program to offer if this one doesn't work. Whoever asks for it
    /// has to tell the user, since the text then goes to another company.
    pub fn next_allowed(self, allowed: &[Self]) -> Option<Self> {
        let mut others = Self::ALL.into_iter().filter(|other| *other != self);
        others.find(|other| allowed.contains(other))
    }
}

/// What the user chose in the settings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    pub program: Program,
    /// Without one, the program uses its own default. `OpenCode` needs one, with
    /// its provider, such as `ollama/qwen3:8b`.
    pub model: Option<String>,
    pub allowed: Vec<Program>,
    /// Other services than the program's own that the user agreed to. An error
    /// about one that is missing has them in the form that belongs here.
    pub services: Vec<Service>,
    /// Names of variables that are passed on, for people who log in with a key.
    pub variables: Vec<String>,
}

/// What the program should write.
pub struct Job {
    /// Our own words. Text from anywhere else belongs into `data`.
    pub instructions: String,
    /// Anything that other people wrote. The program gets it as JSON.
    pub data: Value,
    pub shape: Shape,
}

/// Where and how long programs run.
pub struct Host {
    pub environment: Environment,
    /// A folder of this user only, for nothing else. Each run gets a folder of
    /// its own in it, and the login for Copilot stays there.
    pub folder: PathBuf,
    pub limits: Limits,
}

#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// For everything until the answer is there, with the second try.
    pub answer: Duration,
    /// For each question about the program itself, such as its version.
    pub status: Duration,
    /// Between SIGINT and SIGTERM.
    pub interrupt: Duration,
    /// Between SIGTERM and SIGKILL.
    pub terminate: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            answer: Duration::from_secs(3 * 60),
            status: Duration::from_secs(10),
            interrupt: Duration::from_secs(5),
            terminate: Duration::from_secs(2),
        }
    }
}

/// The text is confidential, so `Debug` leaves it out.
#[derive(Clone, PartialEq)]
pub enum Answer {
    /// Has the shape that the job asked for.
    Checked(Value),
    /// Had another shape twice. The user may still find it useful.
    Raw(String),
}

impl fmt::Debug for Answer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Checked(_) => "Checked(***)",
            Self::Raw(_) => "Raw(***)",
        })
    }
}

#[derive(Debug)]
pub struct Reply {
    pub answer: Answer,
    /// Variables with another login or fewer safeguards that are set, but that
    /// the program did not get.
    pub left_out: Vec<&'static str>,
}

/// How to start a program once. It holds the prompt, so it has no `Debug`.
#[derive(Default)]
struct Launch {
    arguments: Vec<String>,
    /// In addition to those of the user that the program may see.
    variables: Vec<(&'static str, OsString)>,
    /// Variables that name something in the folder of the run.
    run_files: Vec<(&'static str, &'static str, RunFile)>,
    /// What the files `key-1`, `key-2` and so on hold, beside the folder where
    /// the program starts.
    keys: Vec<String>,
    input: String,
    /// Files in which the program keeps what it was told. They are removed
    /// before and after.
    traces: Vec<PathBuf>,
    /// Held during the run, so that it doesn't remove the traces of another.
    lock: Option<PathBuf>,
}

/// What is in the folder of a run before the program starts.
enum RunFile {
    /// Nothing yet.
    New,
    EmptyFolder,
    /// A file that only this user can read.
    Text(String),
}

impl Launch {
    /// A question about the program itself.
    fn question<const N: usize>(arguments: [&str; N]) -> Self {
        Self {
            arguments: arguments.map(String::from).to_vec(),
            ..Self::default()
        }
    }
}

/// What a program said. It has no `Debug` for the same reason.
struct Output {
    is_success: bool,
    code: Option<i32>,
    text: String,
    errors: String,
}

/// An answer that nobody has checked yet.
struct Candidate {
    /// Everything that could be meant, the best guess last.
    values: Vec<Value>,
    /// All of it, for a draft.
    text: String,
}

/// How to talk to one of the programs.
trait Writer: Send + Sync {
    /// Asks for the version, which is always the first question.
    fn version(&self) -> Launch;

    /// What else has to be asked before the run, one after the other, knowing
    /// the answers so far. The version comes first.
    fn question(&self, answers: &[Output]) -> Result<Option<Launch>, AiError> {
        let _ = answers;
        Ok(None)
    }

    /// Other services in files of the user that are known before any question.
    fn services(&self) -> Result<Vec<Service>, AiError> {
        Ok(Vec::new())
    }

    /// `problem` says what was wrong with the answer before.
    fn command(
        &self,
        job: &Job,
        answers: &[Output],
        problem: Option<&str>,
    ) -> Result<Launch, AiError>;

    /// What the output means. This can take a moment, so it may not be called
    /// where others wait.
    fn read(&self, output: &Output) -> Result<Candidate, AiError>;

    /// Finds what would stop a run, knowing all answers.
    fn check(&self, answers: &[Output]) -> Result<(), AiError> {
        let _ = answers;
        Ok(())
    }

    /// Asks if the user is logged in, if the program can say so.
    fn login(&self, answers: &[Output]) -> Option<Launch>;

    fn read_login(&self, output: &Output) -> Login;

    /// What the user should know about this program.
    fn notes(&self, host: &Host) -> Vec<String>;
}
