//! Runs a real agent for one step, in the sandbox and with nobody watching.

use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use tokio::task::spawn_blocking;
use tokio_util::sync::CancellationToken;

use super::claude::Claude;
use super::disks::{Room, room};
use super::follow::{Cut, Followed, follow};
use super::home::{self, HomeError, is_conversation_gone, login_command};
use super::leak::{self, Values};
use super::lines::Lines;
use super::passed::without_codes;
use super::program::{Call, Program};
use super::refusal::Refusal;
use super::watch::{Limit, Watch};
use super::words::Words;
use super::{AgentEnd, AgentPlace, Rights, Sign, StepJob, StepRunner};
use crate::ai;
use crate::domain::work::{LimitKind, StepEnd, WorkId};
use crate::pty::{Launch, Limits, Network, Piped, Size, StartError, start_piped};

/// What Claude Code takes on its standard input, in bytes.
const MOST_INPUT: usize = 10_000_000;

/// Starts a program, or says why not.
type Start = Arc<dyn Fn(Launch, Vec<u8>) -> Result<Piped, StartError> + Send + Sync>;

/// Runs agents, and the tests of a repo. There is no way to do it without the
/// sandbox. At most one step of a conversation may run at a time.
///
/// **Don't use it for the user yet.** What it runs can reach every port of this
/// computer and of the local network, and many services there trust whoever can
/// connect: a browser with remote control, Docker, a database. That has to be
/// closed first.
///
/// All agents share one login, too, which has to end first as well. Each can
/// change it for all others: one that replaces only the login, and not the name of
/// the account beside it, isn't noticed at all, and one that changes both is only
/// noticed at the next start, not by those that run already.
///
/// One command of an agent can fill the disk within a moment, before anybody
/// looks. It is ended then, but what it wrote stays.
pub struct Runner {
    data_dir: PathBuf,
    /// The values of the logins with which steps have begun. Only in memory.
    seen: Arc<Mutex<Values>>,
    pub(super) env: Vec<(String, String)>,
    pub(super) start: Start,
    /// Tells how much is free on a disk.
    pub(super) room: Room,
}

impl Runner {
    /// The logins and conversations of agents are kept in `data_dir`. `env` has
    /// the variables of the user, from which an agent gets only harmless ones.
    pub fn new(data_dir: &Path, env: Vec<(String, String)>) -> Self {
        Self {
            data_dir: data_dir.into(),
            seen: Arc::default(),
            env,
            start: Arc::new(start_piped),
            room,
        }
    }

    /// Whether one of these texts or files holds a value of a login of the agents.
    /// Folders are searched with all that is in them, also the names. Ask before
    /// anything that an agent made is shown, committed or sent.
    ///
    /// It is an error if something can't be read, also the login itself. Then
    /// nobody knows, so treat it like a yes. The answer says nothing else on
    /// purpose: don't tell where it was found together with the text there.
    ///
    /// It knows the login of now and those with which steps of this runner began, so
    /// it helps an agent nothing to replace it. Keep one runner for all steps: a new
    /// one knows only the login of now.
    ///
    /// This is a net and no wall. It doesn't find a value that was split or encoded,
    /// nor one that came and went during a step. It reads files, so it may not be
    /// called where others wait.
    pub fn holds_login(
        &self,
        program: ai::Program,
        texts: &[&str],
        files: &[PathBuf],
    ) -> io::Result<bool> {
        let now = leak::in_use(&self.data_dir, program)?;
        let now = now.and(leak::waiting(&self.data_dir, program)?);
        let seen = self.seen.lock().unwrap_or_else(PoisonError::into_inner);
        let values = seen.clone().and(now);
        drop(seen);
        leak::holds(&values, texts, files)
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
        let start = Arc::clone(&self.start);
        let starting = spawn_blocking(move || {
            let (launch, input) = prepare()?;
            start(launch, input).map_err(Refusal::Start)
        });
        let crashed = |error| Refusal::Start(std::io::Error::other(error).into());
        starting.await.map_err(crashed)?
    }

    /// The limits that we hold ourselves. None of them trusts what runs.
    pub(super) fn watch(
        &self,
        place: &AgentPlace,
        time: Duration,
        quiet: Option<Duration>,
    ) -> Watch {
        let folders = vec![place.folder.clone(), place.git.clone(), place.temp.clone()];
        let mut disks = folders.clone();
        disks.push(self.data_dir.clone());
        let mut watch = Watch::new(time, quiet, folders);
        watch.guard(disks, self.room);
        watch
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
        let seen = self.seen.clone();
        let opening = spawn_blocking(move || {
            let home = home::open(&data_dir, chosen, &work, conversation)?;
            // One that can't be read could not be found in a result later, and the
            // program can't use it either.
            let values = leak::in_use(&data_dir, chosen).map_err(|_| HomeError::NoLogin)?;
            let mut seen = seen.lock().unwrap_or_else(PoisonError::into_inner);
            *seen = std::mem::take(&mut *seen).and(values);
            Ok(home)
        });
        let crashed = |error| Refusal::Start(std::io::Error::other(error).into());
        let mut home = opening.await.map_err(crashed)?.map_err(Refusal::Home)?;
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

    fn refused(&self, refusal: &Refusal, job: &StepJob) -> AgentEnd {
        let end = match refusal {
            Refusal::Home(HomeError::NoLogin | HomeError::OtherAccount) => {
                StepEnd::Login(self.login_command(job))
            }
            _ => {
                let (why, again) = refusal.why();
                let why = why.into();
                StepEnd::Failed { why, again }
            }
        };
        AgentEnd {
            words: Words::of(&refusal.to_string()).text(),
            ..AgentEnd::only(end)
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
        let mut watch = self.watch(place, job.limits.time, Some(job.limits.quiet));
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
            blocked: piped.blocked(),
            is_memory_open: !piped.has_memory_limit(),
            ..end
        };
        let errors = piped.errors().await;
        let is_failure = matches!(end.end, StepEnd::Failed { .. });
        let is_lost = is_failure && program.has_lost(&errors) && self.is_gone(*work, &job).await;
        AgentEnd {
            is_conversation_lost: is_lost,
            ..explain(end, &errors)
        }
    }
}

impl Runner {
    /// Whether the conversation of this job has no file any more. The program and
    /// the agent may say what they want.
    async fn is_gone(&self, work: WorkId, job: &StepJob) -> bool {
        let data_dir = self.data_dir.clone();
        let (program, conversation) = (job.choice.program, job.conversation.id);
        let look = move || is_conversation_gone(&data_dir, program, &work, conversation);
        spawn_blocking(look).await.unwrap_or(false)
    }

    /// What we did to the program counts more than what it says itself.
    pub(super) fn how(
        &self,
        end: StepEnd,
        followed: &Followed,
        is_strange: bool,
        job: &StepJob,
    ) -> StepEnd {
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
                Limit::Room => {
                    let why = "The disk of this computer is nearly full, so the step was stopped";
                    let (why, again) = (why.into(), false);
                    StepEnd::Failed { why, again }
                }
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

/// Adds what only the errors of the program tell. There is no answer if the step
/// wasn't done, also if we ended it.
fn explain(end: AgentEnd, errors: &str) -> AgentEnd {
    let answer = end.answer.filter(|_| matches!(end.end, StepEnd::Done(_)));
    let errors = without_codes(errors);
    let errors = errors.trim();
    let words = if matches!(end.end, StepEnd::Failed { .. }) && !errors.is_empty() {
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
        ..end
    }
}
