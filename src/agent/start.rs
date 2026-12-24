//! Starts the program of an agent for a step, with a home and a copy of the login.

use std::ffi::OsString;
use std::sync::{Arc, PoisonError};

use tokio::task::spawn_blocking;

use super::claude::Claude;
use super::copy::StepCopy;
use super::home::{self, HomeError};
use super::keeper::{Keeper, settle};
use super::leak;
use super::program::{Call, Program};
use super::refusal::Refusal;
use super::{AgentPlace, Rights, Runner, StepJob};
use crate::domain::work::WorkId;
use crate::pty::{AgentHome, Network, Piped};

/// What Claude Code takes on its standard input, in bytes.
const MOST_INPUT: usize = 10_000_000;

impl Runner {
    pub(super) async fn start_agent(
        &self,
        work: &WorkId,
        place: &AgentPlace,
        job: &StepJob,
        program: &Claude,
    ) -> Result<(Piped, Keeper), Refusal> {
        let (home, copy) = self.open_home(work, job).await?;
        let keeper = Keeper::new(copy, Arc::clone(&self.registry), Arc::clone(&self.seen));
        match self.start_in(home, place, job, program).await {
            Ok(piped) => Ok((piped, keeper)),
            Err(refusal) => {
                keeper.finish().await;
                Err(refusal)
            }
        }
    }

    async fn open_home(
        &self,
        work: &WorkId,
        job: &StepJob,
    ) -> Result<(AgentHome, StepCopy), Refusal> {
        let (data_dir, work) = (self.data_dir.clone(), *work);
        let (chosen, conversation) = (job.choice.program, job.conversation.id);
        let crashed = |error| Refusal::Start(std::io::Error::other(error).into());
        let looking = spawn_blocking(move || {
            let folders = home::prepare(&data_dir, chosen)?;
            let left = StepCopy::left(&folders)?;
            Ok((folders, left))
        });
        let (folders, left) = looking.await.map_err(crashed)?.map_err(Refusal::Home)?;
        settle(left, &self.registry, &self.seen).await;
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
            *seen = std::mem::take(&mut *seen).and(values);
            Ok((home, copy))
        });
        opening.await.map_err(crashed)?.map_err(Refusal::Home)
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
        for (name, value) in environment {
            let value = value.into_string().map_err(|_| {
                let why = "The folder for the data of cruisectl has a name that isn't text.";
                Refusal::Home(HomeError::Unusable(why.into()))
            })?;
            home.variables.push((name.into(), value));
        }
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
