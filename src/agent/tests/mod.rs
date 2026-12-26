//! Steps of made-up agents that really run in the sandbox. A shell script plays
//! the program, so nothing here talks to a provider.

mod company;
mod home;
mod leftover;
mod limits;
mod live;
mod login;
mod open_code;
mod planted;
mod renewal;
mod run;
mod test_run;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::account::Account;
use super::owner::{Owner, Registry};
use super::samples::{CONVERSATION, job};
use super::*;
use crate::domain::work::{StepEnd, WorkId};
use crate::git::{AgentGit, LeftBehind};
use crate::pty::network_tests::{MadeUp, PUBLIC, echo};
use crate::pty::tests::fake::{Fake, has_sandbox, script, write};
use crate::pty::{Network, start_piped_with};

const WORK: WorkId = WorkId(Uuid::from_u128(1));
const OTHER: WorkId = WorkId(Uuid::from_u128(2));
/// Says whose login it is.
const ACCOUNT: &str = r#"{"oauthAccount":{"accountUuid":"sam"}}"#;
/// What Claude Code wrote in a run that worked.
const GOOD: &str = include_str!("../claude/tests/lines/build.jsonl");

/// A repo, a runner with a login of its own, and a program to play the agent.
struct Stage {
    fake: Fake,
    data: PathBuf,
    runner: Runner,
    people: Arc<People>,
    /// What the settings of the repo name.
    network: Network,
}

/// Plays the service that knows whose login it is.
#[derive(Default)]
struct People {
    /// The token, and whose it is.
    known: Mutex<Vec<(String, &'static str)>>,
    asked: Mutex<Vec<String>>,
    is_silent: AtomicBool,
    is_slow: AtomicBool,
    answer: Notify,
}

impl People {
    /// The login with this name belongs to this account.
    fn belongs(&self, name: &str, account: &'static str) {
        let mut known = self.known.lock().expect("no panic");
        known.push((a_token(name), account));
    }

    /// Any token belongs to this account.
    fn knows(&self, token: &str, account: &'static str) {
        let mut known = self.known.lock().expect("no panic");
        known.push((token.into(), account));
    }

    /// Whether nobody answers.
    fn is_silent(&self, is_silent: bool) {
        self.is_silent.store(is_silent, Ordering::Relaxed);
    }

    /// From now on an answer waits for [`Self::answers`].
    fn is_slow(&self) {
        self.is_slow.store(true, Ordering::Relaxed);
    }

    fn answers(&self) {
        self.answer.notify_one();
    }

    /// The tokens that it was asked about.
    fn asked(&self) -> Vec<String> {
        self.asked.lock().expect("no panic").clone()
    }
}

#[async_trait]
impl Registry for People {
    async fn owner(&self, token: &str) -> Owner {
        self.asked.lock().expect("no panic").push(token.into());
        if self.is_silent.load(Ordering::Relaxed) {
            return Owner::NoAnswer;
        }
        if self.is_slow.load(Ordering::Relaxed) {
            self.answer.notified().await;
        }
        let known = self.known.lock().expect("no panic");
        let account = known.iter().find(|(known, _)| known == token);
        let account = account.and_then(|(_, id)| Account::new(&(*id).into(), &"home".into()));
        account.map_or(Owner::Nobody, Owner::Is)
    }
}

/// For tests of others: agents with a made-up login. No service is asked whose it is.
pub(crate) fn with_login(data: &Path, env: Vec<(String, String)>) -> Runner {
    let mut runner = Runner::new(data, env);
    // Not the one of this computer.
    runner.company = data.join("company");
    let people = People::default();
    people.is_silent(true);
    runner.registry = Arc::new(people);
    let homes = data.join("agent-homes/claude");
    fs::create_dir_all(homes.join("login")).expect("create");
    write(
        &homes.join("login/.credentials.json"),
        &a_login("the first login"),
    );
    write(&homes.join("account.json"), ACCOUNT);
    runner
}

impl Stage {
    fn new() -> Self {
        let fake = Fake::new();
        let data = fake.home.join("data of ours");
        fs::create_dir(&data).expect("create");
        let mut env = fake.env();
        env[1].1 = format!("{}:/usr/bin:/bin", fake.root.join("bin").display());
        let people = Arc::<People>::default();
        let mut runner = Runner::new(&data, env);
        // Not the one of this computer.
        runner.company = fake.root.join("company");
        runner.registry = Arc::clone(&people) as _;
        let stage = Self {
            runner,
            fake,
            data,
            people,
            network: Network::default(),
        };
        write(&stage.login(), &a_login("the first login"));
        write(&stage.data.join("agent-homes/claude/account.json"), ACCOUNT);
        stage
    }

    /// Does this, and then says that everything went well.
    fn playing(body: &str) -> Self {
        let stage = Self::new();
        stage.play(body);
        stage
    }

    fn play(&self, body: &str) {
        self.play_only(&format!("cat >/dev/null\n{body}\n{}", good()));
    }

    fn play_only(&self, body: &str) {
        script(
            &self.fake.root.join("bin/claude"),
            &format!("#!/bin/sh\n{body}\n"),
        );
    }

    fn counts(&self) -> String {
        fs::read_to_string(self.login()).expect("a login")
    }

    /// How many copies there are.
    fn copies(&self) -> usize {
        let steps = self.data.join("agent-homes/claude/steps");
        steps.read_dir().expect("a folder").count()
    }

    /// Whether a result of this work may not be shown.
    fn holds(&self, work: WorkId, text: &str) -> bool {
        let found = self
            .runner
            .holds_login(crate::ai::Program::Claude, &work, &[text], &[]);
        found.expect("can be read")
    }

    fn login_folder(&self) -> PathBuf {
        self.data.join("agent-homes/claude/login")
    }

    fn login(&self) -> PathBuf {
        self.login_folder().join(".credentials.json")
    }

    fn place(&self) -> AgentPlace {
        let git = AgentGit {
            folder: self.fake.folder.clone(),
            git: self.fake.git.clone(),
            reads: vec![self.fake.objects()],
            submodules: Vec::new(),
            left_behind: LeftBehind::default(),
        };
        let place = AgentPlace::new(&git, self.fake.temp.clone());
        AgentPlace {
            network: self.network.clone(),
            ..place
        }
    }

    /// Every listed host is then the same made-up server.
    async fn with_internet(&mut self) -> Arc<MadeUp> {
        let internet = MadeUp::new(&[&[PUBLIC]], echo().await);
        let outside = Arc::clone(&internet);
        self.runner.start = Arc::new(move |launch, input| {
            let bwrap = Some(Path::new("/usr/bin/bwrap"));
            start_piped_with(launch, input, bwrap, Arc::clone(&outside) as _)
        });
        internet
    }

    async fn run(&self, job: StepJob) -> AgentEnd {
        self.run_for(WORK, job).await
    }

    async fn run_for(&self, work: WorkId, job: StepJob) -> AgentEnd {
        let stop = CancellationToken::new();
        self.runner.run(&work, &self.place(), job, stop).await
    }

    /// What the agent wrote into this file in its temporary folder.
    fn note(&self, name: &str) -> String {
        let file = fs::read_to_string(self.fake.temp.join(name));
        file.expect("a note of the agent")
    }

    /// The numbers of what still runs of the agents of this stage.
    fn running(&self) -> usize {
        let folder = format!("TMPDIR={}", self.fake.temp.display());
        crate::pty::tests::fake::with_variable(&folder).len()
    }
}

/// Puts this login in the place of the one that the step has, as Claude Code does it.
fn renew(login: &str) -> String {
    format!(
        "printf '%s' '{login}' >\"$CLAUDE_CONFIG_DIR/new\"
         mv \"$CLAUDE_CONFIG_DIR/new\" \"$CLAUDE_CONFIG_DIR/.credentials.json\""
    )
}

/// What a step says about its login. `None` if there is nothing to say.
fn said(end: &AgentEnd) -> Option<&str> {
    end.about_login.as_deref()
}

/// The file of a login with this name in its value.
fn a_login(name: &str) -> String {
    let (access, refresh) = (a_token(name), a_token(name).replace("token", "fresh"));
    format!(r#"{{"claudeAiOauth":{{"accessToken":"{access}","refreshToken":"{refresh}"}}}}"#)
}

/// One of which only the first token was renewed.
fn half_renewed(name: &str) -> String {
    let (old, new) = (a_token("the first login"), a_token(name));
    a_login("the first login").replace(&old, &new)
}

/// It looks like a real one: long and in one piece.
fn a_token(name: &str) -> String {
    format!("made-up-token-called-{}", name.replace(' ', "-"))
}

/// Prints the lines of a run that worked.
fn good() -> String {
    format!("cat <<'LINES'\n{GOOD}\nLINES")
}

fn in_conversation(id: u128) -> StepJob {
    let mut job = job();
    job.conversation.id = Uuid::from_u128(id);
    job
}

fn with_limits(time: Duration, quiet: Duration) -> StepJob {
    let mut job = job();
    job.limits.time = time;
    job.limits.quiet = quiet;
    job
}

fn is_done(end: &AgentEnd) -> bool {
    matches!(end.end, StepEnd::Done(_))
}

/// Why the step failed, and whether to try again.
fn failure(end: &AgentEnd) -> (&str, bool) {
    match &end.end {
        StepEnd::Failed { why, again } => (why, *again),
        other => panic!("should have failed: {other:?}"),
    }
}
