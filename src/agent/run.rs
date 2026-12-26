//! Runs a real agent for one step, in the sandbox and with nobody watching.

use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use tokio::task::spawn_blocking;
use tokio_util::sync::CancellationToken;

use super::about::About;
use super::claude::Claude;
use super::company;
use super::disks::{Room, room};
use super::follow::{Cut, Followed, follow};
use super::home::{HomeError, is_conversation_gone, login_command};
use super::leak::{self, Seen};
use super::lines::Lines;
use super::opencode::OpenCode;
use super::owner::{self, Registry};
use super::passed::without_codes;
use super::refusal::Refusal;
use super::start::Agent;
use super::watch::{Limit, Watch};
use super::words::Words;
use super::{AgentEnd, AgentPlace, Sign, StepJob, StepRunner};
use crate::ai;
use crate::domain::work::{LimitKind, StepEnd, WorkId};
use crate::pty::{Launch, Limits, Piped, Size, StartError, start_piped};

/// Starts a program, or says why not.
type Start = Arc<dyn Fn(Launch, Vec<u8>) -> Result<Piped, StartError> + Send + Sync>;

/// Runs agents, and the tests of a repo. There is no way to do it without the
/// sandbox. At most one step of a conversation may run at a time.
///
/// What it runs reaches only its service and what the settings of the user name for
/// this repo. Each step has a copy of the login. If the program renews it, only the
/// part comes back of which the service says that it belongs to the same account, so
/// the user has to log in again some hours later.
///
/// **Call [`Runner::settle_logins`] when the engine starts.** If an engine ends while a
/// step runs, the copy of its login stays until then. Show what it says.
///
/// **Don't use it for the user yet.** Nobody has tried with the real program whether
/// it renews its login as we expect, and what it writes beside it.
///
/// One command of an agent can fill the disk within a moment, before anybody
/// looks. It is ended then, but what it wrote stays.
pub struct Runner {
    pub(super) data_dir: PathBuf,
    /// The values of the logins that steps had. Only in memory.
    pub(super) seen: Arc<Mutex<Seen>>,
    /// What the next step has to tell about the logins of steps that nobody ended.
    pub(super) about_left: Arc<Mutex<Option<About>>>,
    pub(super) env: Vec<(String, String)>,
    pub(super) start: Start,
    /// Knows whose login it is.
    pub(super) registry: Arc<dyn Registry>,
    /// How often to look whether a login was renewed.
    pub(super) pause: Duration,
    /// Tells how much is free on a disk.
    pub(super) room: Room,
    /// Where a company has the folders with its settings.
    pub(super) company: PathBuf,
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
            registry: Arc::new(owner::Claude),
            pause: Duration::from_secs(2),
            about_left: Arc::default(),
            room,
            company: company::PLACE.into(),
        }
    }

    /// Whether one of these texts or files of a work holds a value of a login of the
    /// agents. Folders are searched with all that is in them, also the names. Ask before
    /// anything that an agent made is shown, committed or sent.
    ///
    /// It is an error if something can't be read, also the login itself. Then
    /// nobody knows, so treat it like a yes. The answer says nothing else on
    /// purpose: don't tell where it was found together with the text there.
    ///
    /// It knows the login of now, those with which steps of this runner began, and
    /// those that they renewed, so it helps an agent nothing to replace it. What an
    /// agent put there and nobody confirmed counts only for its own work. Keep one
    /// runner for all steps: a new one knows only the login of now.
    ///
    /// This is a net and no wall. It doesn't find a value that was split or encoded,
    /// nor one that came and went within moments. It reads files, so it may not be
    /// called where others wait.
    pub fn holds_login(
        &self,
        program: ai::Program,
        work: &WorkId,
        texts: &[&str],
        files: &[PathBuf],
    ) -> io::Result<bool> {
        let now = leak::in_use(&self.data_dir, program)?;
        let now = now.and(leak::waiting(&self.data_dir, program)?);
        let seen = self.seen.lock().unwrap_or_else(PoisonError::into_inner);
        let values = seen.of(work).and(now);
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

    fn refused(&self, refusal: &Refusal, job: &StepJob) -> AgentEnd {
        let end = match refusal {
            Refusal::Home(HomeError::NoLogin | HomeError::OtherAccount | HomeError::NoKey(_)) => {
                StepEnd::Login(self.login_command(job))
            }
            Refusal::Stopped => StepEnd::Stopped,
            _ => {
                let (why, again) = refusal.why();
                let why = why.into();
                StepEnd::Failed { why, again }
            }
        };
        AgentEnd {
            words: Words::of(&refusal.to_string()).text(),
            is_conversation_lost: matches!(refusal, Refusal::Home(HomeError::Lost)),
            about_login: self.about_login(None),
            ..AgentEnd::only(end)
        }
    }

    fn login_command(&self, job: &StepJob) -> String {
        login_command(&self.data_dir, job.choice.program)
    }
}

#[async_trait]
impl StepRunner for Runner {
    async fn why_company_stops(&self, program: ai::Program) -> Option<String> {
        Self::why_company_stops(self, program).await
    }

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
        let mut agent = match agent_for(&job) {
            Ok(agent) => agent,
            Err(why) => return AgentEnd::only(StepEnd::Failed { why, again: false }),
        };
        let started = self.start_agent(work, place, &job, &agent, &stop).await;
        let (piped, mut care) = match started {
            Ok(started) => started,
            Err(refusal) => return self.refused(&refusal, &job),
        };
        let program = agent.program();
        // The start can wait for the service, which is no work of the agent either.
        let begun = Instant::now();
        let mut watch = self.watch(place, job.limits.time, Some(job.limits.quiet));
        let mut lines = Lines::default();
        // The program did something else than we asked for, or enough.
        let mut is_over = false;
        let stop_all = stop.child_token();
        let following = follow(&piped, &mut watch, &stop_all, |piece, watch| {
            for line in lines.take(piece) {
                watch.heard();
                for sign in program.read(&line) {
                    match sign {
                        Sign::Strange(_) | Sign::Over => is_over = true,
                        Sign::Retry { at: Some(at) } => watch.waits_until(at),
                        _ => {}
                    }
                }
            }
            !is_over
        });
        let over = CancellationToken::new();
        let following = async {
            let followed = following.await;
            // What comes after it is no work of the agent.
            let took = begun.elapsed();
            over.cancel();
            (followed, took)
        };
        let watching = async {
            care.watch(&over).await;
            stop_all.cancel();
        };
        let ((followed, took), ()) = tokio::join!(following, watching);
        if let Some(line) = lines.last() {
            let signs = program.read(&line);
            is_over |= signs
                .iter()
                .any(|sign| matches!(sign, Sign::Strange(_) | Sign::Over));
        }
        self.count(&mut agent, &care, place, &followed, &stop).await;
        let login = care.finish().await;
        let program = agent.program();
        let end = program.end(followed.code, took);
        let how = self.how(end.end, &followed, is_over, &job);
        let how = match (how, login.verdict.failure()) {
            (how, _) if followed.is_left => how,
            // A stop can also come after the end, while the service is asked.
            (StepEnd::Stopped, _) if stop.is_cancelled() => StepEnd::Stopped,
            (_, Some(why)) => {
                let why = why.into();
                StepEnd::Failed { why, again: false }
            }
            (StepEnd::Login(_), None) if login.is_outdated => {
                let why = "The login was renewed elsewhere while the agent worked".into();
                StepEnd::Failed { why, again: true }
            }
            (how, None) => how,
        };
        let end = AgentEnd {
            end: how,
            about_login: self.about_login(login.verdict.text(login.was_renewed)),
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

    fn about_login(&self, login: Option<String>) -> Option<String> {
        with_left(&self.about_left, login)
    }

    /// What we did to the program counts more than what it says itself.
    pub(super) fn how(
        &self,
        end: StepEnd,
        followed: &Followed,
        is_over: bool,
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
            (Some(Cut::Limit(limit)), _) if !is_over => match limit {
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

/// What the user should know, also about logins that were left before.
pub(super) fn with_left(left: &Mutex<Option<About>>, login: Option<String>) -> Option<String> {
    let left = left.lock().unwrap_or_else(PoisonError::into_inner).take();
    let left = left.map(|left| left.text().into());
    let all: Vec<_> = left.into_iter().chain(login).collect();
    (!all.is_empty()).then(|| all.join(" "))
}

/// Checks what can be known before a start. The reason has the form of the one in
/// [`StepEnd::Failed`].
fn agent_for(job: &StepJob) -> Result<Agent, String> {
    let choice = &job.choice;
    let name = choice.program.name();
    if !choice.allowed.contains(&choice.program) {
        return Err(format!("The settings don't allow {name}"));
    }
    if choice
        .model
        .as_ref()
        .is_some_and(|model| !ai::is_model(model))
    {
        return Err("The name of the model in the settings isn't valid".into());
    }
    match choice.program {
        ai::Program::Claude => Ok(Agent::Claude(Box::new(Claude::new(job)))),
        ai::Program::OpenCode => Ok(Agent::OpenCode(Box::new(OpenCode::new(job)?))),
        ai::Program::Copilot => Err(format!("{name} can't work on a story by itself yet")),
    }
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
