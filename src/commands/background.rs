//! The commands that run and stop the engine.

use std::io;
use std::time::Duration;

use jiff::Timestamp;
use tokio::runtime::{Builder, Runtime};
use tokio::time::timeout;

use super::{Context, say};
use crate::demo;
use crate::engine::lifecycle::{EngineError, run_engine};
use crate::ports::not_connected;
use crate::protocol::ToUi;
use crate::ui::client::{self, ClientError};

/// A wait that is longer than this needs an explanation.
const NOTICE_AFTER: Duration = Duration::from_secs(1);

fn runtime() -> Result<Runtime, String> {
    let runtime = Builder::new_current_thread().enable_all().build();
    runtime.map_err(|error| format!("Could not start: {}. Try again.", error.kind()))
}

/// Runs the engine until it is stopped.
pub(super) fn engine(context: &mut Context, demo: bool) -> Result<(), String> {
    // Leaves the terminal, so that closing it does not reach the engine. This
    // fails if a shell started it as a job of its own, and is not needed then.
    let _ = rustix::process::setsid();
    let ports = if demo {
        demo::ports(Timestamp::now())
    } else {
        not_connected()
    };
    match run_engine(context.paths, ports, demo) {
        Ok(()) => Ok(()),
        // Not a failure: whoever starts an engine wants one to be there.
        Err(error @ EngineError::AlreadyRunning) => say(context, &error.to_string()),
        Err(error) => Err(error.to_string()),
    }
}

/// Stops the engine, but asks first if agents are working.
pub(super) fn stop(context: &mut Context, force: bool, flags: &str) -> Result<(), String> {
    let runtime = runtime()?;
    let connecting = client::connect(context.paths);
    let waiting = || say(context, "Waiting for the engine...");
    let connected = runtime.block_on(with_notice(connecting, waiting))?;
    let Some(mut client) = connected.map_err(|error| error.to_string())? else {
        return say(context, "The engine isn't running.");
    };
    let Some(ToUi::Welcome { busy, .. }) = runtime.block_on(client.next()) else {
        return Err(ClientError::NoAnswer.to_string());
    };
    if busy > 0 && !force && !may_interrupt(context, busy, flags)? {
        return say(context, "Nothing was stopped.");
    }
    let stopping = client.shut_down(context.paths);
    let waiting = || say(context, "Waiting for the engine to finish...");
    let stopped = runtime.block_on(with_notice(stopping, waiting))?;
    stopped.map_err(|error| error.to_string())?;
    say(context, "Stopped.")
}

/// Does the work, and tells the user if it takes longer.
async fn with_notice<T>(
    work: impl Future<Output = T>,
    notice: impl FnOnce() -> Result<(), String>,
) -> Result<T, String> {
    let mut work = std::pin::pin!(work);
    if let Ok(done) = timeout(NOTICE_AFTER, &mut work).await {
        return Ok(done);
    }
    notice()?;
    Ok(work.await)
}

fn may_interrupt(context: &mut Context, busy: usize, flags: &str) -> Result<bool, String> {
    let agents = match busy {
        1 => "1 agent is working.".to_string(),
        _ => format!("{busy} agents are working."),
    };
    if !context.interactive {
        return Err(format!(
            "{agents} To stop anyway, run: cruisectl stop --force{flags}"
        ));
    }
    let answer = ask(context, &format!("{agents} Stop anyway? [y/N] "))
        .map_err(|error| format!("Could not read the answer: {}. Try again.", error.kind()))?;
    Ok(["y", "yes"].contains(&answer.trim().to_lowercase().as_str()))
}

fn ask(context: &mut Context, question: &str) -> io::Result<String> {
    write!(context.output, "{question}")?;
    context.output.flush()?;
    let mut answer = String::new();
    context.input.read_line(&mut answer)?;
    Ok(answer)
}

#[cfg(test)]
mod tests;
