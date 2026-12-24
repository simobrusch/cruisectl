//! Runs a real agent for one step, in the sandbox and with nobody watching.

use std::ffi::OsString;
use std::fmt;
use std::path::{Path, PathBuf};
use std::time::Instant;

use async_trait::async_trait;
use tokio::task::spawn_blocking;
use tokio_util::sync::CancellationToken;

use super::claude::Claude;
use super::follow::{Cut, Followed, follow};
use super::home::{self, HomeError, login_command};
use super::lines::Lines;
use super::passed::without_codes;
use super::program::{Call, Program};
use super::watch::{Limit, Watch};
use super::words::Words;
use super::{AgentEnd, AgentPlace, Rights, Sign, StepJob, StepRunner};
use crate::ai;
use crate::domain::work::{LimitKind, StepEnd, WorkId};
use crate::pty::{Launch, Limits, Piped, Size, StartError, start_piped};

/// What Claude Code takes on its standard input, in bytes.
const MOST_INPUT: usize = 10_000_000;
/// What it says about a conversation that it doesn't have.
const LOST: &str = "No conversation found with session ID";

/// Starts a program, or says why not.
type Start = fn(Launch, Vec<u8>) -> Result<Piped, StartError>;

/// Runs agents, and the tests of a repo. There is no way to do it without the
/// sandbox. At most one step of a conversation may run at a time.
pub struct Runner {
    data_dir: PathBuf,
    pub(super) env: Vec<(String, String)>,
    pub(super) start: Start,
}

/// Why nothing was started.
pub(super) enum Refusal {
    Home(HomeError),
    TooLarge,
    Start(StartError),
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Home(HomeError::NoLogin) => f.write_str("There is no login for agents yet."),
            Self::Home(HomeError::Unusable(why)) => f.write_str(why),
            Self::TooLarge => f.write_str("The agent can't be told more than 10 MB."),
            Self::Start(error) => error.fmt(f),
        }
    }
}

impl Refusal {
    /// In a few words, and whether it helps to try again.
    fn why(&self) -> (&'static str, bool) {
        match self {
            Self::Home(_) => ("The home of the agents can't be used", false),
            Self::TooLarge => (
                "The task is larger than the 10 MB that an agent takes",
                false,
            ),
            Self::Start(error) => match error {
                StartError::NoProgram(_) => ("The program of the agent isn't installed", false),
                StartError::NoSandbox(_) => (
                    "Agents only run in a sandbox, and it doesn't work here",
                    false,
                ),
                StartError::Unsafe(_) => (
                    "The agent was not started, because its limits would not hold",
                    false,
                ),
                StartError::NoFolder(_) => ("The folder of the work can't be opened", false),
                StartError::NotRunnable(_) | StartError::NoInterpreter { .. } => {
                    ("The program of the agent can't be run", false)
                }
                StartError::Io(_) => ("The system could not start the agent", true),
            },
        }
    }
}

impl Runner {
    /// The logins and conversations of agents are kept in `data_dir`. `env` has
    /// the variables of the user, from which an agent gets only harmless ones.
    pub fn new(data_dir: &Path, env: Vec<(String, String)>) -> Self {
        Self {
            data_dir: data_dir.into(),
            env,
            start: start_piped,
        }
    }

    pub(super) fn launch(
        &self,
        program: &str,
        args: Vec<OsString>,
        place: &AgentPlace,
        limits: Limits,
    ) -> Launch {
        Launch {
            program: program.into(),
            args,
            folder: place.folder.clone(),
            env: self.env.clone(),
            size: Size {
                rows: 1,
                columns: 1,
            },
            limits,
        }
    }

    /// Prepares and starts something where nobody waits for this thread. If this
    /// is given up, the program is ended as soon as it has started.
    pub(super) async fn start(
        &self,
        prepare: impl FnOnce() -> Result<(Launch, Vec<u8>), Refusal> + Send + 'static,
    ) -> Result<Piped, Refusal> {
        let start = self.start;
        let starting = spawn_blocking(move || {
            let (launch, input) = prepare()?;
            start(launch, input).map_err(Refusal::Start)
        });
        let crashed = |error| Refusal::Start(std::io::Error::other(error).into());
        starting.await.map_err(crashed)?
    }

    async fn start_agent(
        &self,
        work: &WorkId,
        place: &AgentPlace,
        job: &StepJob,
        program: &Claude,
    ) -> Result<Piped, Refusal> {
        let (data_dir, work) = (self.data_dir.clone(), *work);
        let (chosen, conversation) = (job.choice.program, job.conversation.id);
        let opening = spawn_blocking(move || home::open(&data_dir, chosen, &work, conversation));
        let crashed = |error| Refusal::Start(std::io::Error::other(error).into());
        let mut home = opening.await.map_err(crashed)?.map_err(Refusal::Home)?;
        let Call {
            program,
            arguments,
            environment,
            input,
        } = program.command(job, &home.folder);
        if input.len() > MOST_INPUT {
            return Err(Refusal::TooLarge);
        }
        for (name, value) in environment {
            let value = value.into_string().map_err(|_| {
                let why = "The folder for the data of cruisectl has a name that isn't text.";
                Refusal::Home(HomeError::Unusable(why.into()))
            })?;
            home.variables.push((name.into(), value));
        }
        let args = arguments.into_iter().map(OsString::from).collect();
        let limits = place.limits(Some(home), job.rights == Rights::Write);
        let launch = self.launch(program, args, place, limits);
        self.start(move || Ok((launch, input.into_bytes()))).await
    }

    fn refused(&self, refusal: &Refusal, job: &StepJob) -> AgentEnd {
        if matches!(refusal, Refusal::Home(HomeError::NoLogin)) {
            return AgentEnd::only(StepEnd::Login(self.login_command(job)));
        }
        let (why, again) = refusal.why();
        let why = why.into();
        AgentEnd {
            words: Words::of(&refusal.to_string()).text(),
            ..AgentEnd::only(StepEnd::Failed { why, again })
        }
    }

    fn login_command(&self, job: &StepJob) -> String {
        login_command(&self.data_dir, job.choice.program)
    }
}

#[async_trait]
impl StepRunner for Runner {
    async fn run(
        &self,
        work: &WorkId,
        place: &AgentPlace,
        job: StepJob,
        stop: CancellationToken,
    ) -> AgentEnd {
        if stop.is_cancelled() {
            return AgentEnd::only(StepEnd::Stopped);
        }
        if let Err(why) = check(&job) {
            return AgentEnd::only(StepEnd::Failed { why, again: false });
        }
        let mut program = Claude::new(&job);
        let begun = Instant::now();
        let piped = match self.start_agent(work, place, &job, &program).await {
            Ok(piped) => piped,
            Err(refusal) => return self.refused(&refusal, &job),
        };
        let folders = vec![place.folder.clone(), place.git.clone(), place.temp.clone()];
        let mut watch = Watch::new(job.limits.time, Some(job.limits.quiet), folders);
        let mut lines = Lines::default();
        let mut is_strange = false;
        let followed = follow(&piped, &mut watch, &stop, |piece, watch| {
            for line in lines.take(piece) {
                watch.heard();
                for sign in program.read(&line) {
                    match sign {
                        Sign::Strange(_) => is_strange = true,
                        Sign::Retry { at: Some(at) } => watch.waits_until(at),
                        _ => {}
                    }
                }
            }
            !is_strange
        });
        let followed = followed.await;
        if let Some(line) = lines.last() {
            let signs = program.read(&line);
            is_strange |= signs.iter().any(|sign| matches!(sign, Sign::Strange(_)));
        }
        let end = program.end(followed.code, begun.elapsed());
        let end = AgentEnd {
            end: self.how(end.end, &followed, is_strange, &job),
            left_out: piped.left_out().to_vec(),
            ..end
        };
        explain(end, &piped.errors().await, job.conversation.is_started)
    }
}

impl Runner {
    /// What we did to the program counts more than what it says itself.
    fn how(&self, end: StepEnd, followed: &Followed, is_strange: bool, job: &StepJob) -> StepEnd {
        if followed.is_left {
            let why = "Some processes of the agent could not be ended".into();
            return StepEnd::Failed { why, again: false };
        }
        match (followed.cut, end) {
            // It is ours to say how to log in for agents.
            (None, StepEnd::Login(_)) => StepEnd::Login(self.login_command(job)),
            (Some(Cut::Stopped), _) => StepEnd::Stopped,
            (Some(Cut::Limit(limit)), _) if !is_strange => match limit {
                Limit::Time => StepEnd::Limit(LimitKind::Time),
                Limit::Quiet => StepEnd::Stalled,
            },
            (_, end) => end,
        }
    }
}

/// What can be known before a start. The reason has the form of the one in
/// [`StepEnd::Failed`].
fn check(job: &StepJob) -> Result<(), String> {
    let choice = &job.choice;
    let name = choice.program.name();
    if !choice.allowed.contains(&choice.program) {
        return Err(format!("The settings don't allow {name}"));
    }
    if choice.program != ai::Program::Claude {
        return Err(format!("{name} can't work on a story by itself yet"));
    }
    if choice
        .model
        .as_ref()
        .is_some_and(|model| !ai::is_model(model))
    {
        return Err("The name of the model in the settings isn't valid".into());
    }
    Ok(())
}

/// Adds what only the errors of the program tell.
fn explain(end: AgentEnd, errors: &str, is_started: bool) -> AgentEnd {
    let answer = end.answer.filter(|_| matches!(end.end, StepEnd::Done(_)));
    let is_failure = matches!(end.end, StepEnd::Failed { .. });
    let is_lost = is_failure
        && is_started
        // Otherwise, the agent could have said it.
        && end.spent.turns.is_none()
        && (errors.contains(LOST) || end.words.contains(LOST));
    let errors = without_codes(errors);
    let errors = errors.trim();
    let words = if is_failure && !errors.is_empty() {
        [end.words.as_str(), &Words::of(errors).text()]
            .join("\n\n")
            .trim()
            .to_string()
    } else {
        end.words
    };
    AgentEnd {
        answer,
        words,
        is_conversation_lost: is_lost,
        ..end
    }
}
