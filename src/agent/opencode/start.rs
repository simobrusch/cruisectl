//! Starts `OpenCode` for a step, after some questions to it.

use std::ffi::OsString;
use std::sync::PoisonError;
use std::time::Duration;

use serde_json::Value;
use tokio::task::spawn_blocking;
use tokio_util::sync::CancellationToken;

use super::OpenCode;
use super::command::{environment, session_of, settings};
use super::home::{self, StepHome};
use super::session::{self, Session, Total};
use crate::agent::follow::{Cut, follow};
use crate::agent::home::HomeError;
use crate::agent::refusal::Refusal;
use crate::agent::start::crashed;
use crate::agent::watch::Limit;
use crate::agent::{AgentPlace, Runner, StepJob};
use crate::ai::{self, AiError, Version};
use crate::domain::work::{Conversation, WorkId};
use crate::pty::{AgentHome, Network, Piped, Tail};

const PROGRAM: ai::Program = ai::Program::OpenCode;
/// For one question. It answers at once, unless the computer has a lot to do.
const PATIENCE: Duration = Duration::from_secs(60);
/// The oldest one whose options were looked at.
const FIRST_OF_2: Version = Version(2, 2, 6);
const AFTER_2: Version = Version(3, 0, 0);
/// How much of an answer is kept, in bytes. What it says about its agents has their
/// prompts, which are 20 KiB together.
const MOST_ANSWER: usize = 512 * 1024;

/// What a step needs until its end, or an agent in a terminal.
pub(in crate::agent) struct OpenStep {
    step: StepHome,
    /// To ask about the conversation, with all variables that `OpenCode` needs.
    asked: AgentHome,
    session: String,
    before: Total,
}

impl OpenStep {
    pub(super) fn new(step: StepHome, asked: AgentHome, conversation: Conversation) -> Self {
        Self {
            step,
            asked,
            session: session_of(conversation),
            before: Total::default(),
        }
    }

    /// See [`StepHome::close`].
    pub fn close(self) -> bool {
        self.step.close()
    }
}

/// What the program said to a question.
pub(super) struct Answer {
    text: String,
    is_good: bool,
}

impl Answer {
    /// One that it gave before it failed could be half of it.
    pub fn whole(self) -> Result<String, Refusal> {
        let is_there = self.is_good && !self.text.trim().is_empty();
        is_there.then_some(self.text).ok_or(Refusal::Silent)
    }
}

impl Runner {
    pub(in crate::agent) async fn start_open_code(
        &self,
        work: &WorkId,
        place: &AgentPlace,
        job: &StepJob,
        program: &OpenCode,
        stop: &CancellationToken,
    ) -> Result<(Piped, OpenStep), Refusal> {
        self.check_open_code(place, stop).await?;
        let service = program.service.name;
        let opened = self.open_code_home(work, job.conversation, service).await;
        let (home, step) = opened?;
        let asked = for_questions(&home, program);
        let mut step = OpenStep::new(step, asked, job.conversation);
        match self
            .start_with(home, &mut step, place, job, program, stop)
            .await
        {
            Ok(piped) => Ok((piped, step)),
            Err(refusal) => {
                // Whether there is another key by now doesn't matter here.
                let _ = spawn_blocking(move || step.close()).await;
                Err(refusal)
            }
        }
    }

    /// Before anything else, since the way to log in is another one for other versions.
    pub(super) async fn check_open_code(
        &self,
        place: &AgentPlace,
        stop: &CancellationToken,
    ) -> Result<(), Refusal> {
        let version = self.ask(&["--version"], place, None, stop).await?;
        check_version(&version.whole()?).map_err(Refusal::Version)
    }

    pub(super) async fn open_code_home(
        &self,
        work: &WorkId,
        conversation: Conversation,
        service: &'static str,
    ) -> Result<(AgentHome, StepHome), Refusal> {
        let data_dir = self.data_dir.clone();
        let (work, company) = (*work, self.company_folder(PROGRAM));
        let opening = move || home::open(&data_dir, &work, conversation, service, company);
        let opened = spawn_blocking(opening).await.map_err(crashed)?;
        let (home, step, values) = opened.map_err(Refusal::Home)?;
        let mut seen = self.seen.lock().unwrap_or_else(PoisonError::into_inner);
        seen.add(values);
        Ok((home, step))
    }

    async fn start_with(
        &self,
        home: AgentHome,
        step: &mut OpenStep,
        place: &AgentPlace,
        job: &StepJob,
        program: &OpenCode,
        stop: &CancellationToken,
    ) -> Result<Piped, Refusal> {
        if job.conversation.is_started {
            self.check_conversation(step, place, stop).await?;
        }
        self.start_in(home, place, job, program).await
    }

    /// A login or rights in the conversation would win over ours. Only an agent can have
    /// put them there. Then somebody else would get all that is sent now, or an agent
    /// that may only read could write.
    async fn check_conversation(
        &self,
        step: &mut OpenStep,
        place: &AgentPlace,
        stop: &CancellationToken,
    ) -> Result<(), Refusal> {
        let question = ["auth", "list", "--standalone", "--format=json"];
        let asked = Some(step.asked.clone());
        let logins = self.ask(&question, place, asked, stop).await?.whole()?;
        let logins = serde_json::from_str::<Vec<Value>>(logins.trim());
        if !logins.map_err(|_| Refusal::Silent)?.is_empty() {
            return Err(Refusal::Home(HomeError::Lost));
        }
        match self.look_at(step, place, stop).await? {
            Session::Known {
                total,
                has_rights: false,
            } => {
                step.before = total;
                Ok(())
            }
            Session::Known { .. } | Session::Missing => Err(Refusal::Home(HomeError::Lost)),
        }
    }

    /// What the step has used up, also for summaries. `None` if that isn't sure.
    pub(in crate::agent) async fn total_of(
        &self,
        step: &OpenStep,
        place: &AgentPlace,
        stop: &CancellationToken,
    ) -> Option<Total> {
        // Whoever stops a step doesn't want to wait for this.
        if stop.is_cancelled() {
            return None;
        }
        match self.look_at(step, place, stop).await {
            Ok(Session::Known { total, .. }) => total.since(step.before),
            Ok(Session::Missing) | Err(_) => None,
        }
    }

    async fn look_at(
        &self,
        step: &OpenStep,
        place: &AgentPlace,
        stop: &CancellationToken,
    ) -> Result<Session, Refusal> {
        let id = format!("sessionID={}", step.session);
        let question = ["api", "session.get", "--param", &id, "--standalone"];
        let asked = Some(step.asked.clone());
        let answer = self.ask(&question, place, asked, stop).await?;
        match session::read(&answer.text, &step.session) {
            // It says that with an error.
            Some(Session::Missing) => Ok(Session::Missing),
            Some(known) if answer.is_good => Ok(known),
            _ => Err(Refusal::Silent),
        }
    }

    /// Asks the program about itself, in the sandbox and without a network.
    pub(super) async fn ask(
        &self,
        question: &[&str],
        place: &AgentPlace,
        home: Option<AgentHome>,
        stop: &CancellationToken,
    ) -> Result<Answer, Refusal> {
        let limits = place.limits(home, false, Network::default());
        let arguments = question.iter().map(OsString::from).collect();
        let launch = self.launch(PROGRAM.command(), arguments, place, limits);
        let piped = self.start(move || Ok((launch, Vec::new()))).await?;
        let mut watch = self.watch(place, PATIENCE, None);
        let mut text = Tail::new(MOST_ANSWER);
        let followed = follow(&piped, &mut watch, stop, |piece, _| {
            text.add(piece);
            true
        });
        let followed = followed.await;
        match followed.cut {
            Some(Cut::Stopped) => Err(Refusal::Stopped),
            Some(Cut::Limit(Limit::Room)) => Err(Refusal::NoRoom),
            Some(Cut::Limit(Limit::Time | Limit::Quiet)) => Err(Refusal::Silent),
            None => Ok(Answer {
                text: text.text(),
                is_good: followed.code == Some(0),
            }),
        }
    }
}

/// The same home as for the step, with all that `OpenCode` has to know about it.
fn for_questions(home: &AgentHome, program: &OpenCode) -> AgentHome {
    let mut asked = home.clone();
    for (name, value) in environment(&home.folder, &settings(program, &home.folder)) {
        let value = value.to_string_lossy().into_owned();
        asked.variables.push((name.into(), value));
    }
    asked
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
        advice: "Agents need OpenCode 2, from 2.2.6 on.",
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
