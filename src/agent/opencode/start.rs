//! Starts `OpenCode` for a step, after two questions to it.

use std::ffi::OsString;
use std::sync::PoisonError;
use std::time::Duration;

use serde_json::Value;
use tokio::task::spawn_blocking;
use tokio_util::sync::CancellationToken;

use super::OpenCode;
use super::command::environment;
use super::home::{self, StepHome};
use crate::agent::follow::{Cut, follow};
use crate::agent::home::HomeError;
use crate::agent::live::open_code::FIRST_OF_2;
use crate::agent::refusal::Refusal;
use crate::agent::start::crashed;
use crate::agent::{AgentPlace, Runner, StepJob};
use crate::ai::{self, AiError, Version};
use crate::domain::work::WorkId;
use crate::pty::{AgentHome, Network, Piped, Tail};

const PROGRAM: ai::Program = ai::Program::OpenCode;
/// For one question. It answers at once, unless the computer has a lot to do.
const PATIENCE: Duration = Duration::from_secs(60);
const AFTER_2: Version = Version(3, 0, 0);
/// How much of an answer is kept, in bytes.
const MOST_ANSWER: usize = 64 * 1024;

impl Runner {
    pub(in crate::agent) async fn start_open_code(
        &self,
        work: &WorkId,
        place: &AgentPlace,
        job: &StepJob,
        program: &OpenCode,
        stop: &CancellationToken,
    ) -> Result<(Piped, StepHome), Refusal> {
        let version = self.ask(&["--version"], place, None, stop).await?;
        check_version(&version).map_err(Refusal::Version)?;
        let (home, step) = self.open_code_home(work, job, program).await?;
        match self.start_with(home, place, job, program, stop).await {
            Ok(piped) => Ok((piped, step)),
            Err(refusal) => {
                // Whether there is another key by now doesn't matter here.
                let _ = spawn_blocking(move || step.close()).await;
                Err(refusal)
            }
        }
    }

    async fn open_code_home(
        &self,
        work: &WorkId,
        job: &StepJob,
        program: &OpenCode,
    ) -> Result<(AgentHome, StepHome), Refusal> {
        let data_dir = self.data_dir.clone();
        let (work, conversation, service) = (*work, job.conversation, program.service.name);
        let opening = move || home::open(&data_dir, &work, conversation, service);
        let opened = spawn_blocking(opening).await.map_err(crashed)?;
        let (home, step, values) = opened.map_err(Refusal::Home)?;
        let mut seen = self.seen.lock().unwrap_or_else(PoisonError::into_inner);
        seen.add(values);
        Ok((home, step))
    }

    /// A login in the conversation would win over our key. Only an agent can have put it
    /// there, and then somebody else would get all that this step sends.
    async fn start_with(
        &self,
        home: AgentHome,
        place: &AgentPlace,
        job: &StepJob,
        program: &OpenCode,
        stop: &CancellationToken,
    ) -> Result<Piped, Refusal> {
        if job.conversation.is_started {
            let mut asked = home.clone();
            for (name, value) in environment(program, &home.folder) {
                let value = value.to_string_lossy().into_owned();
                asked.variables.push((name.into(), value));
            }
            let question = ["auth", "list", "--standalone", "--format=json"];
            let logins = self.ask(&question, place, Some(asked), stop).await?;
            let logins = serde_json::from_str::<Vec<Value>>(logins.trim());
            match logins {
                Ok(logins) if logins.is_empty() => {}
                Ok(_) => return Err(Refusal::Home(HomeError::Lost)),
                Err(_) => return Err(Refusal::Silent),
            }
        }
        self.start_in(home, place, job, program).await
    }

    /// Asks the program about itself, in the sandbox and without a network.
    async fn ask(
        &self,
        question: &[&str],
        place: &AgentPlace,
        home: Option<AgentHome>,
        stop: &CancellationToken,
    ) -> Result<String, Refusal> {
        let limits = place.limits(home, false, Network::default());
        let arguments = question.iter().map(OsString::from).collect();
        let launch = self.launch(PROGRAM.command(), arguments, place, limits);
        let piped = self.start(move || Ok((launch, Vec::new()))).await?;
        let mut watch = self.watch(place, PATIENCE, None);
        let mut answer = Tail::new(MOST_ANSWER);
        let followed = follow(&piped, &mut watch, stop, |piece, _| {
            answer.add(piece);
            true
        });
        let followed = followed.await;
        if followed.cut == Some(Cut::Stopped) {
            return Err(Refusal::Stopped);
        }
        Ok(answer.text())
    }
}

/// Refuses versions that nobody has looked at, since they may not keep to our settings.
fn check_version(text: &str) -> Result<(), AiError> {
    let version = Version::find(text);
    if version.is_some_and(|version| version >= FIRST_OF_2 && version < AFTER_2) {
        return Ok(());
    }
    Err(AiError::WrongVersion {
        program: PROGRAM,
        version: version.map(|version| version.to_string()),
        advice: "Agents that work by themselves need OpenCode 2, from 2.2.6 on.",
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_versions_that_we_know_are_used() {
        for good in ["2.2.6", "opencode v2.6.7\n", "2.99.0"] {
            assert_eq!(check_version(good), Ok(()), "{good}");
        }
        for bad in ["1.19.6", "2.2.5", "3.0.0", "local", ""] {
            let error = check_version(bad).expect_err(bad).to_string();
            assert!(error.contains("OpenCode 2, from 2.2.6 on"), "{error}");
        }
    }
}
