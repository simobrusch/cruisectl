//! The commands that run and stop the engine.

use std::io;
use std::sync::Arc;
use std::time::Duration;

use jiff::Timestamp;
use tokio::runtime::{Builder, Runtime};
use tokio::time::{sleep, timeout};

use super::{Context, say};
use crate::clean::clean;
use crate::cli::Service;
use crate::demo;
use crate::domain::Snapshot;
use crate::engine::account::{Access, Account};
use crate::engine::github_account::{GitHubAccess, GitHubAccount};
use crate::engine::lifecycle::{EngineError, run_engine};
use crate::engine::lock::Lock;
use crate::engine::log::Hidden;
use crate::engine::settings_file::SettingsFile;
use crate::files::is_missing;
use crate::github::connect;
use crate::jira::Web;
use crate::paths::Paths;
use crate::ports::{Ports, not_connected};
use crate::protocol::{PROTOCOL, ToEngine, ToUi};
use crate::store::{self, Copies, Store, StoreError};
use crate::ui::client::{self, Client, ClientError};

pub(super) const TELL_LIMIT: Duration = Duration::from_secs(5);
/// How long it may take to stop.
pub(super) const LEAVE_LIMIT: Duration = client::STOP_PATIENCE;
const ASK_AGAIN: Duration = Duration::from_millis(50);
/// A wait that is longer than this needs an explanation.
const NOTICE_AFTER: Duration = Duration::from_secs(1);

pub(super) fn runtime() -> Result<Runtime, String> {
    let runtime = Builder::new_current_thread().enable_all().build();
    runtime.map_err(|error| format!("Could not start: {}. Try again.", error.kind()))
}

/// Runs the engine until it is stopped.
pub(super) fn engine(context: &mut Context, demo: bool) -> Result<(), String> {
    // Leaves the terminal, so that closing it does not reach the engine. This
    // fails if a shell started it as a job of its own, and is not needed then.
    let _ = rustix::process::setsid();
    let settings = || SettingsFile::new(context.paths.config_file.clone(), &context.flags);
    let ports = |hidden: &Hidden| {
        if demo {
            demo::ports(Timestamp::now())
        } else {
            let github = GitHubAccess {
                settings: settings(),
                flags: context.flags.clone(),
                store: context.store.clone(),
                env: Box::new(|name| std::env::var(name).ok()),
                connect: Box::new(|wanted| Box::pin(connect(wanted))),
                hidden: hidden.clone(),
            };
            // Whoever acts there has to be the one who reads.
            let github = Arc::new(GitHubAccount::new(github));
            let access = Access {
                settings: settings(),
                flags: context.flags.clone(),
                store: context.store.clone(),
                env: Box::new(|name| std::env::var(name).ok()),
                web: Box::new(Web::new),
                hidden: hidden.clone(),
            };
            Ports {
                jira: Arc::new(Account::new(access)),
                github: github.clone(),
                hands: github,
                ..not_connected()
            }
        }
    };
    match run_engine(context.paths, ports, demo) {
        Ok(()) => Ok(()),
        // Not a failure: whoever starts an engine wants one to be there.
        Err(error @ EngineError::AlreadyRunning) => say(context, &error.to_string()),
        Err(error) => Err(error.to_string()),
    }
}

/// Lets a running engine log in anew. It reads the token itself, so none is
/// sent. What the user did is done already, so a failure is only a note.
pub(super) fn tell_of_login(context: &mut Context, service: Service) -> Result<Told, String> {
    let told = tell_engine(context, ToEngine::LoginChanged(service))?;
    if told == Told::Stranger {
        let flags = &context.flags;
        let text = "The running engine doesn't use this yet. To stop it, run: cruisectl stop";
        say(context, &format!("{text}{flags}"))?;
    }
    Ok(told)
}

/// Lets a running engine forget the account and all of its data. One that is
/// about to end may not have heard it, so this waits for its end.
pub(super) fn tell_of_logout(context: &mut Context, service: Service) -> Result<Told, String> {
    let paths = context.paths;
    if service == Service::Jira && !is_missing(&paths.database) {
        // Whatever happens to the engine, the next start knows. Only if all else
        // fails, it matters whether this worked, and then the user hears it.
        let _ = store::mark(&paths.database);
    }
    let told = tell_engine(context, ToEngine::LoggedOut(service))?;
    if told != Told::Leaving {
        return Ok(told);
    }
    let limit = context.leave_limit;
    let waiting = async { timeout(limit, tell_the_next(paths, service)).await };
    let notice = || say(context, "Waiting for the engine to finish...");
    let told = runtime()?.block_on(with_notice(waiting, notice))?;
    Ok(told.unwrap_or(Told::Stranger))
}

/// Usually there is none once the old engine has ended.
async fn tell_the_next(paths: &Paths, service: Service) -> Told {
    loop {
        sleep(ASK_AGAIN).await;
        match tell(paths, ToEngine::LoggedOut(service)).await {
            Ok(Told::Leaving) => {}
            told => return told.unwrap_or(Told::Stranger),
        }
    }
}

/// Deletes what the database has of a service, which only an engine or this may
/// use. So no engine may be running. The error says what is left and what is next.
pub(super) fn forget(context: &Context, service: Service) -> Result<(), String> {
    let database = &context.paths.database;
    if is_missing(database) {
        return Ok(());
    }
    let result = match service {
        Service::Jira => with_store(context.paths, |store| store.forget_board(Copies::Delete)),
        Service::Github => with_store(context.paths, Store::forget_github),
    };
    let why = match result {
        Ok(true) => return Ok(()),
        Ok(false) => "The engine starts or stops just now.".to_string(),
        Err(error) => error.to_string(),
    };
    let (what, name) = match service {
        Service::Jira => ("board is", "jira"),
        Service::Github => ("pull requests are", "github"),
    };
    let next = if service == Service::Jira && store::is_marked(database) {
        "The next start of cruisectl deletes it. To do it now, run"
    } else {
        "To delete it, run"
    };
    let flags = &context.flags;
    Err(format!(
        "the saved {what} still on the disk: {why} {next}: cruisectl logout {name}{flags}"
    ))
}

/// Returns whether it could: an engine that has the lock may use the database.
fn with_store(
    paths: &Paths,
    work: impl FnOnce(&mut Store) -> Result<(), StoreError>,
) -> Result<bool, EngineError> {
    let Some(_lock) = Lock::take(&paths.lock)? else {
        return Ok(false);
    };
    work(&mut Store::open(&paths.database)?)?;
    Ok(true)
}

fn tell_engine(context: &Context, news: ToEngine) -> Result<Told, String> {
    let telling = async { timeout(context.tell_limit, tell(context.paths, news)).await };
    let told = runtime()?.block_on(telling);
    // It is there, but gave no answer in time or not one that this knows.
    Ok(told.ok().and_then(Result::ok).unwrap_or(Told::Stranger))
}

/// Who heard of a new login.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Told {
    /// An engine in which so many sessions go on.
    Engine(usize),
    /// None is running.
    Nobody,
    /// The engine is about to end, and may not have heard it.
    Leaving,
    /// The engine is of another version or gave no answer.
    Stranger,
}

async fn tell(paths: &Paths, news: ToEngine) -> Result<Told, ClientError> {
    let Some(mut client) = client::connect(paths).await? else {
        return Ok(Told::Nobody);
    };
    let welcome = client.next().await;
    let busy = match welcome {
        Some(ToUi::Welcome { protocol, busy, .. }) if protocol == PROTOCOL => busy,
        _ => return Ok(Told::Stranger),
    };
    client.send(news)?;
    let is_leaving = client.leave().await;
    Ok(if is_leaving {
        Told::Leaving
    } else {
        Told::Engine(busy)
    })
}

/// Stops the engine, but asks first if agents or shells are running. In a demo,
/// only the shells count.
pub(super) fn stop(context: &mut Context, force: bool, demo: bool) -> Result<(), String> {
    let runtime = runtime()?;
    let connecting = client::connect(context.paths);
    let waiting = || say(context, "Waiting for the engine...");
    let connected = runtime.block_on(with_notice(connecting, waiting))?;
    let Some(mut client) = connected.map_err(|error| error.to_string())? else {
        return say(context, "The engine isn't running.");
    };
    let Some(ToUi::Welcome { busy, protocol, .. }) = runtime.block_on(client.next()) else {
        return Err(ClientError::NoAnswer.to_string());
    };
    if !force {
        // An engine of another version doesn't say more than how many.
        let shown = if protocol == PROTOCOL {
            runtime.block_on(shown(&mut client, context.tell_limit))
        } else {
            None
        };
        let names = shown.as_deref().map(Snapshot::sessions_to_lose);
        if busy > 0 && !may_interrupt(context, (busy, demo), &names.unwrap_or_default())? {
            return say(context, "Nothing was stopped.");
        }
        if let Some(works) = shown.as_deref().and_then(Snapshot::works_at_stop) {
            say(context, &clean(&works))?;
        }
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

/// What the engine shows, if it tells it.
async fn shown(client: &mut Client, limit: Duration) -> Option<Box<Snapshot>> {
    match timeout(limit, client.next()).await {
        Ok(Some(ToUi::Snapshot(snapshot))) => Some(snapshot),
        _ => None,
    }
}

fn may_interrupt(
    context: &mut Context,
    (busy, demo): (usize, bool),
    names: &[String],
) -> Result<bool, String> {
    let kind = if demo { "shell" } else { "session" };
    let names = match names {
        [] => String::new(),
        names => format!(": {}", clean(&names.join(", "))),
    };
    let sessions = match busy {
        1 => format!("1 {kind} is running{names}."),
        _ => format!("{busy} {kind}s are running{names}."),
    };
    if !context.interactive {
        let flags = &context.flags;
        return Err(format!(
            "{sessions} To stop anyway, run: cruisectl stop --force{flags}"
        ));
    }
    let answer = ask(context, &format!("{sessions} Stop anyway? [y/N] "))
        .map_err(|error| format!("Could not read the answer: {}. Try again.", error.kind()))?;
    Ok(["y", "yes"].contains(&answer.trim().to_lowercase().as_str()))
}

pub(super) fn ask(context: &mut Context, question: &str) -> io::Result<String> {
    write!(context.output, "{question}")?;
    context.output.flush()?;
    let mut answer = String::new();
    context.input.read_line(&mut answer)?;
    Ok(answer)
}

#[cfg(test)]
pub(super) mod tests;
