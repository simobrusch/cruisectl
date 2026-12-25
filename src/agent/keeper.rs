//! Watches the login of a step, and takes back what the program has renewed.
//!
//! That happens while the step still runs, so that steps that begin meanwhile get the
//! new one: the service may not take the old one any more.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use tokio::task::spawn_blocking;
use tokio::time::{Instant, sleep};
use tokio_util::sync::CancellationToken;

use super::copy::{StepCopy, Taken};
use super::leak::{self, Seen};
use super::login::Tokens;
use super::owner::{Owner, Registry};
use super::verdict::{Verdict, more_urgent};

/// How long to wait before the service is asked about the same login again.
const NEXT_TRY: Duration = Duration::from_secs(30);
/// No program renews its login that often in one step. An agent could put a new one
/// there each time, until nobody looks any more.
const MOST_CHANGES: usize = 20;

pub(super) struct Keeper {
    copy: StepCopy,
    registry: Arc<dyn Registry>,
    /// All values that no result may hold.
    seen: Arc<Mutex<Seen>>,
    /// How often to look for a new login.
    pause: Duration,
    /// The last new one, what came of it, and when.
    last: Option<(Tokens, Verdict, Instant)>,
    changes: usize,
    is_renewed: bool,
    is_foreign: bool,
}

/// What came of the login of a step.
pub(super) struct Finished {
    pub verdict: Verdict,
    /// Whether a renewed one was taken back, whatever came after it.
    pub was_renewed: bool,
    /// Whether another one counts by now. So one that didn't work was only an old one.
    pub is_outdated: bool,
}

impl Keeper {
    pub fn new(
        copy: StepCopy,
        registry: Arc<dyn Registry>,
        seen: Arc<Mutex<Seen>>,
        pause: Duration,
    ) -> Self {
        Self {
            is_renewed: copy.is_renewed,
            copy,
            registry,
            seen,
            pause,
            last: None,
            changes: 0,
            is_foreign: false,
        }
    }

    /// Ends when the step may not go on with its login, or when it is `over`.
    ///
    /// Wait for that end, and don't drop it before. A look that is cut off can have
    /// put a renewed login in its place already, and then nobody knows of it.
    pub async fn watch(&mut self, over: &CancellationToken) {
        while !matches!(self.look(false).await, Verdict::Foreign | Verdict::Restless) {
            tokio::select! {
                () = over.cancelled() => return,
                () = sleep(self.pause) => {}
            }
        }
    }

    /// Looks a last time. Nothing of the step may run any more.
    pub async fn finish(mut self) -> Finished {
        let verdict = match self.look(true).await {
            // The agent can have put the old one back.
            Verdict::Ours if self.is_renewed => Verdict::Renewed,
            verdict => verdict,
        };
        let copy = self.copy;
        let is_outdated = spawn_blocking(move || {
            let is_outdated = copy.is_outdated();
            // Otherwise the next start asks again.
            if verdict != Verdict::NoAnswer {
                copy.delete();
            }
            is_outdated
        });
        Finished {
            verdict,
            was_renewed: self.is_renewed,
            is_outdated: is_outdated.await.unwrap_or(false),
        }
    }

    pub(super) async fn look(&mut self, is_last: bool) -> Verdict {
        // The agent can put the old one back before it ends.
        if self.is_foreign {
            return Verdict::Foreign;
        }
        if self.changes > MOST_CHANGES {
            return Verdict::Restless;
        }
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
        if let Some((last, verdict, at)) = &self.last
            && *last == new
        {
            let is_worth_it = is_last || at.elapsed() >= NEXT_TRY;
            if *verdict != Verdict::NoAnswer || !is_worth_it {
                return *verdict;
            }
        } else if new == old {
            return Verdict::Ours;
        } else {
            self.changes += 1;
            if self.changes > MOST_CHANGES {
                return Verdict::Restless;
            }
        }
        let verdict = self.judge(&new, &old, now).await;
        self.last = Some((new, verdict, Instant::now()));
        verdict
    }

    async fn judge(&mut self, new: &Tokens, old: &Tokens, file: Vec<u8>) -> Verdict {
        // Nobody could find it in a result later, or it would be in every one.
        let (Some(access), Some(refresh)) = (leak::one(&new.access), leak::one(&new.refresh))
        else {
            return Verdict::Broken;
        };
        // An agent could plant a harmless word, and then no result would be shown any
        // more. So what nobody has confirmed only counts for this work.
        let work = self.copy.work;
        self.remember(|seen| seen.add_for(work, access.clone().and(refresh)));
        if new.is_half_of(old) {
            return Verdict::Unclear;
        }
        match self.registry.owner(&new.access).await {
            Owner::Is(account) if account.is_same_as(&self.copy.account) => {
                self.remember(|seen| seen.add(access));
                let copy = self.copy.clone();
                let taking = spawn_blocking(move || copy.take_back(&file));
                match taking.await {
                    Ok(Ok((taken, login))) => {
                        if taken == Taken::Yes {
                            self.copy.login = login;
                            self.is_renewed = true;
                        }
                        Verdict::Ours
                    }
                    _ => Verdict::NoAnswer,
                }
            }
            Owner::Is(_) => {
                self.is_foreign = true;
                Verdict::Foreign
            }
            Owner::Nobody => Verdict::Unclear,
            Owner::NoAnswer => Verdict::NoAnswer,
        }
    }

    fn remember(&self, add: impl FnOnce(&mut Seen)) {
        add(&mut self.seen.lock().unwrap_or_else(PoisonError::into_inner));
    }
}

/// Takes back what steps have renewed that nobody ended, such as after a crash, and
/// says what the user should know about it. If the service can't be asked, they wait
/// for the next time.
pub(super) async fn settle(
    left: Vec<StepCopy>,
    registry: &Arc<dyn Registry>,
    seen: &Arc<Mutex<Seen>>,
) -> Option<&'static str> {
    let mut told = None;
    for copy in left {
        let (registry, seen) = (Arc::clone(registry), Arc::clone(seen));
        let keeper = Keeper::new(copy, registry, seen, Duration::ZERO);
        let Finished {
            verdict,
            was_renewed,
            is_outdated,
        } = keeper.finish().await;
        // If another login counts by now, there is nothing to do about this one.
        if let Some(text) = verdict.text_of_left(was_renewed).filter(|_| !is_outdated) {
            told = Some(more_urgent(told, text));
        }
        if verdict == Verdict::NoAnswer {
            break;
        }
    }
    told
}
