//! Steps of made-up agents that really run in the sandbox. A shell script plays
//! the program, so nothing here talks to a provider.

mod home;
mod limits;
mod login;
mod run;
mod test_run;

use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::samples::{CONVERSATION, job};
use super::*;
use crate::domain::work::{StepEnd, WorkId};
use crate::git::{AgentGit, LeftBehind};
use crate::pty::tests::fake::{Fake, has_sandbox, script, write};

const WORK: WorkId = WorkId(Uuid::from_u128(1));
/// Says whose login it is.
const ACCOUNT: &str = r#"{"oauthAccount":{"accountUuid":"sam"}}"#;
/// What Claude Code wrote in a run that worked.
const GOOD: &str = include_str!("../claude/tests/lines/build.jsonl");

/// A repo, a runner with a login of its own, and a program to play the agent.
struct Stage {
    fake: Fake,
    data: PathBuf,
    runner: Runner,
}

impl Stage {
    fn new() -> Self {
        let fake = Fake::new();
        let data = fake.home.join("data of ours");
        fs::create_dir(&data).expect("create");
        let mut env = fake.env();
        env[1].1 = format!("{}:/usr/bin:/bin", fake.root.join("bin").display());
        let stage = Self {
            runner: Runner::new(&data, env),
            fake,
            data,
        };
        write(&stage.login(), &a_login("the first login"));
        for file in ["login/.claude.json", "account.json"] {
            let folder = stage.data.join("agent-homes/claude");
            write(&folder.join(file), ACCOUNT);
        }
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
        AgentPlace::new(&git, self.fake.temp.clone())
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

/// The file of a login with this name in its value.
fn a_login(name: &str) -> String {
    format!(r#"{{"accessToken":"{}"}}"#, a_token(name))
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
