//! Starts the program of an agent for a step, with a home and a copy of the login.

use std::ffi::OsString;
use std::io;
use std::sync::{Arc, PoisonError};

use tokio::task::{JoinError, spawn_blocking};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::about;
use super::claude::Claude;
use super::copy::StepCopy;
use super::follow::Followed;
use super::home::{self, Folders, HomeError};
use super::keeper::{Finished, Keeper, Settled, settle};
use super::leak;
use super::opencode::{self, Count, OpenCode, OpenStep};
use super::program::{Call, Program};
use super::refusal::Refusal;
use super::verdict::Verdict;
use super::{AgentPlace, Rights, Runner, StepJob};
use crate::ai;
use crate::domain::work::WorkId;
use crate::pty::{AgentHome, Network, Piped};

/// What a program takes on its standard input, in bytes.
const MOST_INPUT: usize = 10_000_000;

const UNCHECKED: &str = "An agent was cut off earlier, and its login could not be checked. \
     cruisectl tries it again.";

/// What is known about the logins of agents while none of them runs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Logins {
    /// What the user should know. It stays until they log in for agents again.
    pub about: Option<String>,
    /// Whether it helps to call [`Runner::settle_logins`] again later.
    pub is_open: bool,
}

/// The program that does a step.
pub(super) enum Agent {
    Claude(Box<Claude>),
    OpenCode(Box<OpenCode>),
}

impl Agent {
    pub fn program(&mut self) -> &mut dyn Program {
        match self {
            Self::Claude(program) => program.as_mut(),
            Self::OpenCode(program) => program.as_mut(),
        }
    }
}

/// The login of a step, until its end.
pub(super) enum Care {
    /// The program can renew it.
    Login(Keeper),
    /// It stays as it is.
    Key(OpenStep),
}

impl Care {
    /// See [`Keeper::watch`].
    pub async fn watch(&mut self, over: &CancellationToken) {
        match self {
            Self::Login(keeper) => keeper.watch(over).await,
            Self::Key(_) => over.cancelled().await,
        }
    }

    /// Nothing of the step may run any more.
    pub async fn finish(self) -> Finished {
        let step = match self {
            Self::Login(keeper) => return keeper.finish().await,
            Self::Key(step) => step,
        };
        let is_outdated = spawn_blocking(move || step.close()).await;
        Finished {
            verdict: Verdict::Ours,
            was_renewed: false,
            is_outdated: is_outdated.unwrap_or(false),
            about: None,
            is_left: false,
        }
    }
}

impl Runner {
    /// Finds out what the program doesn't tell about the price by itself. Nothing of the
    /// step may run any more, but its home is still needed.
    pub(super) async fn count(
        &self,
        agent: &mut Agent,
        care: &Care,
        place: &AgentPlace,
        followed: &Followed,
        stop: &CancellationToken,
    ) {
        if let (Agent::OpenCode(program), Care::Key(step)) = (agent, care) {
            let is_open = followed.cut.is_some() || followed.is_left;
            program.count(match self.total_of(step, place, stop).await {
                Some(total) if is_open => Count::AtLeast(total),
                Some(total) => Count::All(total),
                None => Count::Unknown,
            });
        }
    }

    pub(super) async fn start_agent(
        &self,
        work: &WorkId,
        place: &AgentPlace,
        job: &StepJob,
        agent: &Agent,
        stop: &CancellationToken,
    ) -> Result<(Piped, Care), Refusal> {
        self.check_company(job.choice.program).await?;
        match agent {
            Agent::Claude(program) => {
                let started = self.start_claude(work, place, job, program.as_ref()).await;
                started.map(|(piped, keeper)| (piped, Care::Login(keeper)))
            }
            Agent::OpenCode(program) => {
                let started = self.start_open_code(work, place, job, program, stop).await;
                started.map(|(piped, step)| (piped, Care::Key(step)))
            }
        }
    }

    /// Before anything of the program runs.
    pub(super) async fn check_company(&self, program: ai::Program) -> Result<(), Refusal> {
        let why = self.why_company_stops(program).await;
        why.map_or(Ok(()), |why| Err(Refusal::Company(why)))
    }

    async fn start_claude(
        &self,
        work: &WorkId,
        place: &AgentPlace,
        job: &StepJob,
        program: &Claude,
    ) -> Result<(Piped, Keeper), Refusal> {
        let (program_of, conversation) = (job.choice.program, job.conversation.id);
        let (home, copy) = self.open_home(work, program_of, conversation).await?;
        let keeper = Keeper::new(
            copy,
            Arc::clone(&self.registry),
            Arc::clone(&self.seen),
            self.pause,
        );
        match self.start_in(home, place, job, program).await {
            Ok(piped) => Ok((piped, keeper)),
            Err(refusal) => {
                keeper.finish().await;
                Err(refusal)
            }
        }
    }

    /// Takes over or deletes the logins of steps that nobody ended, such as after a
    /// crash. Each step does that first, but the next one may never come. Says what the
    /// user should know about the login that counts, also from earlier. It can wait for
    /// the service.
    pub async fn settle_logins(&self, program: ai::Program) -> Logins {
        let folders = Folders::new(&self.data_dir, program);
        let steps = folders.steps.clone();
        // Without an answer, the next look says what is wrong.
        if let Ok(false) = spawn_blocking(move || steps.is_dir()).await {
            return Logins::default();
        }
        if program == ai::Program::OpenCode {
            // Its keys are never renewed.
            let tidying = spawn_blocking(move || opencode::tidy_up(&folders));
            if let Err(error) = tidying.await.map_err(io::Error::other).flatten() {
                tracing::warn!("could not tidy up after agents: {}", error.kind());
            }
            return Logins::default();
        }
        let (folders, settled) = match self.settle_left(program).await {
            Ok(settled) => settled,
            Err(refusal) => {
                tracing::warn!("the logins of earlier steps could not be settled: {refusal}");
                return Logins {
                    about: Some(refusal.to_string()),
                    is_open: true,
                };
            }
        };
        let reading = spawn_blocking(move || {
            let _all = folders.lock()?;
            about::read(&folders)
        });
        let about = match reading.await.map_err(io::Error::other).flatten() {
            Ok(None) if settled.is_open => Some(UNCHECKED.into()),
            Ok(about) => about.map(|about| about.text().into()),
            Err(error) => {
                let kind = error.kind();
                Some(format!(
                    "What is known about the login of the agents can't be read: {kind}. If \
                     agents can't log in any more, log in for them again."
                ))
            }
        };
        let is_open = settled.is_open;
        Logins { about, is_open }
    }

    async fn settle_left(&self, program: ai::Program) -> Result<(Folders, Settled), Refusal> {
        let data_dir = self.data_dir.clone();
        let looking = spawn_blocking(move || {
            let folders = home::prepare(&data_dir, program)?;
            let left = StepCopy::left(&folders)?;
            Ok((folders, left))
        });
        let (folders, left) = looking.await.map_err(crashed)?.map_err(Refusal::Home)?;
        let settled = settle(left, &self.registry, &self.seen).await;
        if let Some(about) = settled.about {
            let left = &self.about_left;
            let mut left = left.lock().unwrap_or_else(PoisonError::into_inner);
            *left = Some(about.or_more_urgent(*left));
        }
        Ok((folders, settled))
    }

    pub(super) async fn open_home(
        &self,
        work: &WorkId,
        program: ai::Program,
        conversation: Uuid,
    ) -> Result<(AgentHome, StepCopy), Refusal> {
        let (folders, _) = self.settle_left(program).await?;
        let work = *work;
        let company = self.company_folder(program);
        let seen = self.seen.clone();
        let opening = spawn_blocking(move || {
            let (mut home, copy) = home::open(&folders, &work, conversation)?;
            // What a company has set counts for an agent as well. It can read all of it,
            // like each user of the computer, so a key in there is no secret.
            home.reads = vec![company];
            // One that can't be read could not be found in a result later, and the
            // program can't use it either.
            let Ok(values) = leak::in_use_of(&copy.login) else {
                copy.delete();
                return Err(HomeError::NoLogin);
            };
            let mut seen = seen.lock().unwrap_or_else(PoisonError::into_inner);
            seen.add(values);
            drop(seen);
            Ok((home, copy))
        });
        let (home, copy) = opening.await.map_err(crashed)?.map_err(Refusal::Home)?;
        if copy.is_new {
            // What was to be told is about the login before.
            let about = &self.about_left;
            about.lock().unwrap_or_else(PoisonError::into_inner).take();
        }
        Ok((home, copy))
    }

    pub(super) async fn start_in(
        &self,
        mut home: AgentHome,
        place: &AgentPlace,
        job: &StepJob,
        program: &dyn Program,
    ) -> Result<Piped, Refusal> {
        let Call {
            program,
            arguments,
            environment,
            input,
            hosts,
        } = program.command(job, &home.folder);
        if input.len() > MOST_INPUT {
            return Err(Refusal::TooLarge);
        }
        add_variables(&mut home, environment)?;
        let args = arguments.into_iter().map(OsString::from).collect();
        let may_write = job.rights == Rights::Write;
        let mut hosts: Vec<_> = hosts.iter().copied().map(String::from).collect();
        if may_write {
            hosts.extend_from_slice(&place.network.hosts);
        }
        let network = Network {
            hosts,
            local_port: None,
        };
        let limits = place.limits(Some(home), may_write, network);
        let launch = self.launch(program, args, place, limits);
        self.start(move || Ok((launch, input.into_bytes()))).await
    }
}

/// Those that the program gets besides the usual ones.
pub(super) fn add_variables(
    home: &mut AgentHome,
    variables: Vec<(&'static str, OsString)>,
) -> Result<(), Refusal> {
    for (name, value) in variables {
        let value = value.into_string().map_err(|_| {
            let why = "The folder for the data of cruisectl has a name that isn't text.";
            Refusal::Home(HomeError::Unusable(why.into()))
        })?;
        home.variables.push((name.into(), value));
    }
    Ok(())
}

pub(super) fn crashed(error: JoinError) -> Refusal {
    Refusal::Start(io::Error::other(error).into())
}
