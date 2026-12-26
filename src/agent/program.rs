//! How to talk to the program of an agent.

use std::ffi::OsString;
use std::fmt;
use std::path::Path;
use std::time::Duration;

use jiff::Timestamp;

use super::{AgentEnd, StepJob};

/// How to start a program for one step. It holds the prompt, so it has no
/// `Debug`.
pub(crate) struct Call {
    /// What it is called in `PATH`.
    pub program: &'static str,
    pub arguments: Vec<String>,
    /// All that the program needs beside the usual variables, such as `PATH`.
    pub environment: Vec<(&'static str, OsString)>,
    /// For its standard input, which has to be closed afterwards.
    pub input: String,
    /// The hosts of its service, which it can't work without.
    pub hosts: &'static [&'static str],
}

/// What a line of a running program means. All text in it is safe to show.
#[derive(Clone, PartialEq, Eq)]
pub enum Sign {
    /// Something moved, but there is nothing to show.
    Alive,
    /// What the agent says.
    Words(String),
    /// The name of a tool that it uses.
    Tool(String),
    /// The program will try again by itself, then if it says when.
    Retry { at: Option<Timestamp> },
    /// The provider's limit is reached. The program ends by itself.
    Limit { until: Option<Timestamp> },
    /// The program runs in another way than we asked for, and this says how.
    /// It has to be stopped at once.
    Strange(String),
    /// A limit is reached that the program doesn't hold itself. It has to be stopped at
    /// once.
    Over,
}

/// Leaves out all texts, because they come from the agent or a repo.
impl fmt::Debug for Sign {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Alive => "Alive",
            Self::Words(_) => "Words(***)",
            Self::Tool(_) => "Tool(***)",
            Self::Retry { .. } => "Retry",
            Self::Limit { .. } => "Limit",
            Self::Strange(_) => "Strange(***)",
            Self::Over => "Over",
        })
    }
}

/// Knows one program: its options, and the lines it writes. There is a new one
/// for each step.
pub(crate) trait Program: Send + Sync {
    /// `home` is the folder with the login and the conversations, named as the
    /// program sees it.
    fn command(&self, job: &StepJob, home: &Path) -> Call;

    /// Takes one line of the output, see [`Lines`](super::lines::Lines).
    fn read(&mut self, line: &[u8]) -> Vec<Sign>;

    /// How the step ended, after all lines were read. There is no `code` if a
    /// signal ended the program. `took` is the measured time from its start to
    /// its end, because no program tells it reliably.
    fn end(&self, code: Option<i32>, took: Duration) -> AgentEnd;

    /// Whether the program says that it doesn't know the conversation to go on
    /// with. `errors` is what it wrote to its standard error. An agent can write
    /// there too, so this alone proves nothing.
    fn has_lost(&self, errors: &str) -> bool;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_has_no_foreign_text() {
        let foreign = || "from a repo".to_string();
        for sign in [
            Sign::Words(foreign()),
            Sign::Tool(foreign()),
            Sign::Strange(foreign()),
        ] {
            let text = format!("{sign:?}");
            assert!(!text.contains("repo"), "{text}");
        }
        assert_eq!(format!("{:?}", Sign::Alive), "Alive");
    }
}
