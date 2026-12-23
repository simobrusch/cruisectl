//! Which programs are there, without asking them for an answer.

use tokio_util::sync::CancellationToken;

use super::copilot;
use super::run::writer;
use super::talk::{Talk, agreed};
use super::version::Version;
use super::{AiError, Choice, Host, Launch, Program};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Login {
    Yes,
    No,
    /// The program has no way to ask, or needs no login for a local model.
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Status {
    pub program: Program,
    pub version: Option<String>,
    pub login: Login,
    /// What to run in a terminal to log in.
    pub login_command: String,
    /// Why the program can't be used, apart from the login.
    pub problem: Option<AiError>,
    /// What the user should know before a text goes to this program: what
    /// stays on the computer, and which settings are not used.
    pub notes: Vec<String>,
}

/// Asks the program itself, in the same way as for an answer, and reads no
/// file with a login.
pub async fn status(host: &Host, choice: &Choice) -> Status {
    let program = choice.program;
    let mut status = Status {
        program,
        version: None,
        login: Login::Unknown,
        login_command: match program {
            Program::Copilot => copilot::login_command(host),
            _ => program.login_command().into(),
        },
        problem: None,
        notes: Vec::new(),
    };
    if let Err(problem) = ask(host, choice, &mut status).await {
        status.problem = Some(problem);
    }
    status
}

/// What is true for every program.
fn general_notes(host: &Host) -> Vec<String> {
    let mut notes = vec![
        "If you logged in to a server of your own, your text goes there.".into(),
        "cruisectl can't show an address that your organization sets.".into(),
    ];
    if host.environment.has_proxy() {
        notes.push("Your proxy can read what goes to an address with http://.".into());
    }
    notes
}

/// Fills in what it finds until something doesn't work.
async fn ask(host: &Host, choice: &Choice, status: &mut Status) -> Result<(), AiError> {
    let writer = writer(host, choice);
    let cancel = CancellationToken::new();
    let mut talk = Talk::new(host, choice.program, &cancel)?;
    // A wrong setting is no reason to hide the version.
    let question = match &writer {
        Ok(writer) => writer.version(),
        Err(_) => Launch::question(["--version"]),
    };
    let version = talk.ask(&question).await?;
    status.version = Version::find(&version.text).map(|version| version.to_string());
    let writer = writer?;
    status.notes = writer.notes(host);
    status.notes.extend(general_notes(host));
    talk.pass(&agreed(host, choice, writer.as_ref())?);
    let mut answers = vec![version];
    while let Some(question) = writer.question(&answers)? {
        answers.push(talk.ask(&question).await?);
    }
    if let Some(question) = writer.login(&answers) {
        status.login = writer.read_login(&talk.ask(&question).await?);
    }
    // Finds everything that would stop an answer, but sends nothing.
    writer.check(&answers)
}
