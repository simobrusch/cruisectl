//! Watches the login of a step, and takes back what the program has renewed.
//!
//! That happens while the step still runs, so that steps that begin meanwhile get the
//! new one: the service may not take the old one any more.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use tokio::task::spawn_blocking;
use tokio::time::{Instant, sleep};

use super::copy::{StepCopy, Taken};
use super::leak::{self, Values};
use super::login::Tokens;
use super::owner::{Owner, Registry};

/// How often to look for a new login.
const PAUSE: Duration = Duration::from_secs(2);
/// How long to wait before the service is asked about the same login again.
const NEXT_TRY: Duration = Duration::from_secs(30);
/// An agent could put a new one there each time.
const MOST_QUESTIONS: usize = 20;

/// What is known about the login that a step has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Verdict {
    /// It is ours, and if it was renewed, that is kept.
    Ours,
    /// It was changed, and nobody confirmed that it is ours.
    Unclear,
    /// Nobody could be asked. It can help to ask again later.
    NoAnswer,
    /// It is gone, broken or only half there.
    Broken,
    /// It belongs to another account.
    Foreign,
}

pub(super) struct Keeper {
    copy: StepCopy,
    registry: Arc<dyn Registry>,
    /// All values that no result may hold.
    seen: Arc<Mutex<Values>>,
    /// The last one that the service was asked about, what came of it, and when.
    asked: Option<(Tokens, Verdict, Instant)>,
    questions: usize,
}

impl Keeper {
    pub fn new(copy: StepCopy, registry: Arc<dyn Registry>, seen: Arc<Mutex<Values>>) -> Self {
        Self {
            copy,
            registry,
            seen,
            asked: None,
            questions: 0,
        }
    }

    /// Ends only when the step has the login of another account.
    pub async fn watch(&mut self) {
        while self.look(false).await != Verdict::Foreign {
            sleep(PAUSE).await;
        }
    }

    /// Looks a last time, and says also whether a login that didn't work was only an
    /// old one. Nothing of the step may run any more.
    pub async fn finish(mut self) -> (Verdict, bool) {
        let verdict = self.look(true).await;
        let copy = self.copy;
        let is_outdated = spawn_blocking(move || {
            let is_outdated = copy.is_outdated();
            // Otherwise the next start asks again.
            if verdict != Verdict::NoAnswer {
                copy.delete();
            }
            is_outdated
        });
        (verdict, is_outdated.await.unwrap_or(false))
    }

    pub(super) async fn look(&mut self, is_last: bool) -> Verdict {
        let copy = self.copy.clone();
        let read = spawn_blocking(move || copy.now()).await;
        let Some(now) = read.ok().and_then(Result::ok) else {
            return Verdict::Broken;
        };
        if now == self.copy.login {
            return Verdict::Ours;
        }
        let (Some(new), Some(old)) = (Tokens::read(&now), Tokens::read(&self.copy.login)) else {
            return Verdict::Broken;
        };
        if new == old {
            return Verdict::Ours;
        }
        if new.is_half_of(&old) {
            return Verdict::Unclear;
        }
        if let Some((tokens, verdict, at)) = &self.asked
            && *tokens == new
        {
            let is_worth_it = is_last || at.elapsed() >= NEXT_TRY;
            if *verdict != Verdict::NoAnswer || !is_worth_it {
                return *verdict;
            }
        }
        if self.questions >= MOST_QUESTIONS && !is_last {
            return Verdict::Unclear;
        }
        self.questions += 1;
        let verdict = self.ask(&new, now).await;
        self.asked = Some((new, verdict, Instant::now()));
        verdict
    }

    async fn ask(&mut self, new: &Tokens, file: Vec<u8>) -> Verdict {
        match self.registry.owner(&new.access).await {
            Owner::Is(account) if account.is_same_as(&self.copy.account) => {
                self.remember(&file);
                let copy = self.copy.clone();
                let taking = spawn_blocking(move || copy.take_back(&file));
                match taking.await {
                    Ok(Ok((taken, login))) => {
                        if taken == Taken::Yes {
                            self.copy.login = login;
                        }
                        Verdict::Ours
                    }
                    _ => Verdict::NoAnswer,
                }
            }
            Owner::Is(_) => Verdict::Foreign,
            // An agent could plant a harmless word, and then no result would be shown.
            Owner::Nobody => Verdict::Unclear,
            Owner::NoAnswer => {
                self.remember(&file);
                Verdict::NoAnswer
            }
        }
    }

    fn remember(&self, login: &[u8]) {
        if let Ok(values) = leak::values(login) {
            let mut seen = self.seen.lock().unwrap_or_else(PoisonError::into_inner);
            *seen = std::mem::take(&mut *seen).and(values);
        }
    }
}

/// Takes back what steps have renewed that nobody ended, such as after a crash. If the
/// service can't be asked, they wait for the next start.
pub(super) async fn settle(
    left: Vec<StepCopy>,
    registry: &Arc<dyn Registry>,
    seen: &Arc<Mutex<Values>>,
) {
    for copy in left {
        let keeper = Keeper::new(copy, Arc::clone(registry), Arc::clone(seen));
        if keeper.finish().await.0 == Verdict::NoAnswer {
            break;
        }
    }
}
