//! Asks `gh`, the program of GitHub, for its login.
//!
//! Its token can be short-lived. Then `gh` renews it while it answers, and saves
//! the new one. If it died before that, the user would be logged out everywhere.
//! So nothing here ever ends it: it runs on when nobody waits any more.

use std::env;
use std::ffi::OsString;
use std::io;
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use tokio::sync::oneshot;
use tokio::time::{Instant, timeout_at};
use zeroize::Zeroizing;

use crate::secrets::Secret;

/// Then the user learns that it waits. A locked keyring can take any time.
const PATIENCE: Duration = Duration::from_secs(60);

const SHORTEST: Duration = Duration::from_secs(1);

/// There is one for the whole program, so that `gh` runs only once at a time.
static OF_SYSTEM: LazyLock<Gh> = LazyLock::new(|| Gh::of(vec!["gh".into()]));

/// Why there is no login.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum NoLogin {
    NotInstalled,
    /// Nobody is logged in there.
    Nobody,
    /// It would have to log in again.
    Expired,
    /// It failed for another reason, or said something that is no token.
    Odd,
    /// It hasn't answered yet and goes on.
    Waits,
}

/// Since when the current call runs.
#[derive(Default)]
struct Calls {
    /// Whoever holds this may start `gh`.
    turn: Arc<tokio::sync::Mutex<()>>,
    since: Arc<Mutex<Option<Instant>>>,
}

#[derive(Clone)]
pub(crate) struct Gh {
    /// The program and what comes before its other words.
    command: Vec<OsString>,
    patience: Duration,
    calls: Arc<Calls>,
}

impl Gh {
    pub fn of_system() -> &'static Self {
        &OF_SYSTEM
    }

    pub fn of(command: Vec<OsString>) -> Self {
        Self {
            command,
            patience: PATIENCE,
            calls: Arc::default(),
        }
    }

    #[cfg(test)]
    pub fn waiting(self, patience: Duration) -> Self {
        Self { patience, ..self }
    }

    /// The token for this host, of this person if there is one. Nobody waits for it
    /// after `latest`, and the caller may give up at any time.
    pub(super) async fn login(
        &self,
        host: &str,
        user: Option<&str>,
        latest: Instant,
    ) -> Result<Secret, NoLogin> {
        let words = ["auth", "token", "--hostname", host];
        let user = user.into_iter().flat_map(|user| ["--user", user]);
        let words = words.into_iter().chain(user).map(OsString::from);
        let command = self.command.iter().cloned().chain(words).collect();
        // Whoever comes later doesn't have to wait as long again, but the user may
        // have opened the keyring just now.
        let (now, since) = (Instant::now(), *self.since());
        let ends = (since.unwrap_or(now) + self.patience).max(now + SHORTEST);
        let answer = timeout_at(ends.min(latest), self.ask(command)).await;
        answer.unwrap_or(Err(NoLogin::Waits))
    }

    async fn ask(&self, command: Vec<OsString>) -> Result<Secret, NoLogin> {
        let turn = self.calls.turn.clone().lock_owned().await;
        let (sender, answer) = oneshot::channel();
        *self.since() = Some(Instant::now());
        let since = self.calls.since.clone();
        // The end of the program waits for the threads of the runtime, but not for
        // this one.
        let started = thread::Builder::new().spawn(move || {
            let answer = run(&command);
            *since.lock().unwrap_or_else(PoisonError::into_inner) = None;
            drop(turn);
            // Nobody listens any more if it took too long.
            let _ = sender.send(answer);
        });
        if started.is_err() {
            *self.since() = None;
            return Err(NoLogin::Odd);
        }
        answer.await.unwrap_or(Err(NoLogin::Odd))
    }

    fn since(&self) -> std::sync::MutexGuard<'_, Option<Instant>> {
        let since = self.calls.since.lock();
        since.unwrap_or_else(PoisonError::into_inner)
    }
}

fn run(command: &[OsString]) -> Result<Secret, NoLogin> {
    let (program, words) = command.split_first().ok_or(NoLogin::NotInstalled)?;
    let output = Command::new(program)
        .args(words)
        .stdin(Stdio::null())
        // A signal to our group is not meant for it.
        .process_group(0)
        .output();
    let output = output.map_err(|error| match error.kind() {
        io::ErrorKind::NotFound => NoLogin::NotInstalled,
        // Also if only a folder in PATH can't be read.
        io::ErrorKind::PermissionDenied if !is_there(program) => NoLogin::NotInstalled,
        _ => NoLogin::Odd,
    })?;
    let (text, errors) = (Zeroizing::new(output.stdout), Zeroizing::new(output.stderr));
    if !output.status.success() {
        return Err(why(&errors));
    }
    let token = std::str::from_utf8(&text).map_or("", str::trim);
    let is_token = !token.is_empty() && token.chars().all(|c| c.is_ascii_graphic());
    is_token.then(|| Secret::new(token)).ok_or(NoLogin::Odd)
}

/// What the errors of `gh` mean. They can quote anything, so nobody else gets them.
fn why(errors: &[u8]) -> NoLogin {
    let says = |words: &str| errors.windows(words.len()).any(|x| x == words.as_bytes());
    if says("no oauth token found") {
        NoLogin::Nobody
    } else if says("has expired") {
        NoLogin::Expired
    } else {
        NoLogin::Odd
    }
}

fn is_there(program: &OsString) -> bool {
    let folders = env::var_os("PATH").unwrap_or_default();
    let mut places = env::split_paths(&folders).map(|folder| folder.join(program));
    places.any(|place| place.is_file())
}
