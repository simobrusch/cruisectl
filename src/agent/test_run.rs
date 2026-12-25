//! Runs the tests of a repo in the sandbox, without the home of an agent.

use std::time::Duration;

use tokio_util::sync::CancellationToken;

use super::follow::{Cut, follow};
use super::lines::Lines;
use super::passed::{Names, without_codes};
use super::watch::Limit;
use super::words::readable;
use super::{AgentPlace, Runner};
use crate::pty::Tail;

/// How much of the end of the output is kept, in bytes.
const MOST_OUTPUT: usize = 64 * 1024;

/// How a run of tests came to its end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TestStop {
    /// The command ended by itself.
    Ended,
    TimeUp,
    /// We ended it because the disk was nearly full.
    DiskFull,
    Stopped,
}

/// It is about the files that lie in the folder, and not about a commit: those
/// that Git ignores count as well, and an agent can have left some that make the
/// tests pass. Only a run in a clean copy of a commit says something about that.
///
/// All text in it comes from the code of the repo, so it is safe to show, but
/// it has no `Debug`.
#[derive(Clone, PartialEq, Eq)]
pub struct TestEnd {
    pub how: TestStop,
    /// There is none if a signal ended the command, or we did.
    pub code: Option<i32>,
    /// The end of what it wrote, safe to show.
    pub output: String,
    /// The names of the tests that passed and didn't fail in the same run, as the
    /// output says it. Files with results, such as those of `JUnit`, are not read.
    /// Whoever wrote the tests can write anything there, and there can be names
    /// though the command failed. There are none if we don't know the test
    /// program.
    pub passed: Vec<String>,
    /// Nothing limited the memory, because systemd can't do it here.
    pub is_memory_open: bool,
    /// What it wanted to reach and wasn't allowed to, or couldn't, as short sentences
    /// without a full stop. Show them, since a test or an install can fail for that.
    pub blocked: Vec<String>,
}

impl TestEnd {
    /// It didn't run.
    fn stopped() -> Self {
        Self {
            how: TestStop::Stopped,
            code: None,
            output: String::new(),
            passed: Vec::new(),
            is_memory_open: false,
            blocked: Vec::new(),
        }
    }
}

impl Runner {
    /// Runs this command in bash in the folder of the work, where it may change
    /// files as an agent may. It is refused for the same reasons, and then the
    /// error says why. It ends only when nothing of it runs any more.
    ///
    /// The first line that fails ends it, and a pipe fails with any of its parts.
    /// So `cmd | head` can fail because `head` doesn't read everything. What the
    /// command starts in the background and doesn't wait for has no say. Neither has
    /// what bash takes for a question: in `lint && test`, or after `!` or `if`, a
    /// failure of `lint` ends nothing, and the next line decides. So each command
    /// belongs on a line of its own.
    ///
    /// The command has a network of its own. It reaches the servers that it starts
    /// itself on a TCP port, the package servers of the place, and its one port of
    /// this computer. So a database for tests has to listen on that port, or be started
    /// by the command.
    pub async fn run_test(
        &self,
        place: &AgentPlace,
        command: &str,
        limit: Duration,
        stop: CancellationToken,
    ) -> Result<TestEnd, String> {
        if stop.is_cancelled() {
            return Ok(TestEnd::stopped());
        }
        // On a line of its own, so that the command can have a comment.
        let script = format!("exec 2>&1\n{command}\n");
        let args = ["-e", "-o", "pipefail", "-c", &script].map(Into::into);
        let network = place.network.clone();
        let launch = self.launch(
            "/bin/bash",
            args.into(),
            place,
            place.limits(None, true, network),
        );
        let started = self.start(move || Ok((launch, Vec::new()))).await;
        let piped = started.map_err(|refusal| refusal.to_string())?;
        let mut watch = self.watch(place, limit, None);
        let mut lines = Lines::default();
        let mut names = Names::default();
        let mut output = Tail::new(MOST_OUTPUT);
        let mut read = |line: Vec<u8>| names.add(&String::from_utf8_lossy(&line));
        let followed = follow(&piped, &mut watch, &stop, |piece, _| {
            output.add(piece);
            lines.take(piece).into_iter().for_each(&mut read);
            true
        });
        let followed = followed.await;
        lines.last().into_iter().for_each(&mut read);
        if followed.is_left {
            return Err("Some processes of the tests could not be ended.".into());
        }
        let how = match followed.cut {
            None => TestStop::Ended,
            Some(Cut::Stopped) => TestStop::Stopped,
            Some(Cut::Limit(Limit::Room)) => TestStop::DiskFull,
            Some(Cut::Limit(_)) => TestStop::TimeUp,
        };
        Ok(TestEnd {
            how,
            code: followed.code.filter(|_| how == TestStop::Ended),
            output: shown(&output),
            passed: names.passed(),
            is_memory_open: !piped.has_memory_limit(),
            blocked: piped.blocked(),
        })
    }
}

fn shown(output: &Tail) -> String {
    let text = readable(&without_codes(&output.text()));
    match output.left_out() {
        0 => text,
        left_out => format!("[{left_out} bytes left out]\n{text}"),
    }
}
