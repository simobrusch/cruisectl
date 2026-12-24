//! Runs the tests of a repo in the sandbox, without the home of an agent.

use std::time::Duration;

use tokio_util::sync::CancellationToken;

use super::follow::{Cut, follow};
use super::lines::Lines;
use super::passed::{passed, without_codes};
use super::watch::Watch;
use super::words::readable;
use super::{AgentPlace, Runner};
use crate::pty::Tail;

/// How much of the end of the output is kept, in bytes.
const MOST_OUTPUT: usize = 64 * 1024;
/// More names than that help nobody.
const MOST_NAMES: usize = 10_000;

/// How a run of tests came to its end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TestStop {
    /// The command ended by itself.
    Ended,
    TimeUp,
    Stopped,
}

/// All text in it comes from the code of the repo, so it is safe to show, but
/// it has no `Debug`.
#[derive(Clone, PartialEq, Eq)]
pub struct TestEnd {
    pub how: TestStop,
    /// There is none if a signal ended the command, or we did.
    pub code: Option<i32>,
    /// The end of what it wrote, safe to show.
    pub output: String,
    /// The names of the tests that passed, as the output says it. Whoever wrote
    /// the tests can write anything there. There are none if we don't know the
    /// test program.
    pub passed: Vec<String>,
}

impl Runner {
    /// Runs this command in a shell in the folder of the work, where it may
    /// change files as an agent may. It is refused for the same reasons, and
    /// then the error says why. It ends only when nothing of it runs any more.
    ///
    /// The command can reach the network, but no local sockets. So a database
    /// for tests has to listen on a TCP port.
    pub async fn run_test(
        &self,
        place: &AgentPlace,
        command: &str,
        limit: Duration,
        stop: CancellationToken,
    ) -> Result<TestEnd, String> {
        if stop.is_cancelled() {
            return Ok(TestEnd {
                how: TestStop::Stopped,
                code: None,
                output: String::new(),
                passed: Vec::new(),
            });
        }
        // On a line of its own, so that the command can have a comment.
        let script = format!("exec 2>&1\n{command}\n");
        let args = vec!["-c".into(), script.into()];
        let launch = self.launch("/bin/sh", args, place, place.limits(None, true));
        let started = self.start(move || Ok((launch, Vec::new()))).await;
        let piped = started.map_err(|refusal| refusal.to_string())?;
        let mut watch = Watch::new(limit, None, Vec::new());
        let mut lines = Lines::default();
        let mut names = Vec::new();
        let mut output = Tail::new(MOST_OUTPUT);
        let mut read = |line: Vec<u8>| {
            if names.len() < MOST_NAMES {
                names.extend(passed(&String::from_utf8_lossy(&line)));
            }
        };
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
            Some(Cut::Limit(_)) => TestStop::TimeUp,
        };
        Ok(TestEnd {
            how,
            code: followed.code.filter(|_| how == TestStop::Ended),
            output: shown(&output),
            passed: names,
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
