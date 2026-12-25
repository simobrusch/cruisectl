//! Starts the program of an agent for a step, with a home and a copy of the login.

use std::ffi::OsString;
use std::io;
use std::sync::{Arc, PoisonError};

use tokio::task::{JoinError, spawn_blocking};
use uuid::Uuid;

use super::about;
use super::claude::Claude;
use super::copy::StepCopy;
use super::home::{self, Folders, HomeError};
use super::keeper::{Keeper, Settled, settle};
use super::leak;
use super::program::{Call, Program};
use super::refusal::Refusal;
use super::{AgentPlace, Rights, Runner, StepJob};
use crate::ai;
use crate::domain::work::WorkId;
use crate::pty::{AgentHome, Network, Piped};

/// What Claude Code takes on its standard input, in bytes.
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

impl Runner {
    pub(super) async fn start_agent(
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
        let steps = Folders::new(&self.data_dir, program).steps;
        // Without an answer, the next look says what is wrong.
        if let Ok(false) = spawn_blocking(move || steps.is_dir()).await {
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
        let seen = self.seen.clone();
        let opening = spawn_blocking(move || {
            let (home, copy) = home::open(&folders, &work, conversation)?;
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

    async fn start_in(
        &self,
        mut home: AgentHome,
        place: &AgentPlace,
        job: &StepJob,
        program: &Claude,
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
