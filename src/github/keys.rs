//! The login of a client. It can be renewed, but never becomes another person's.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use tokio::sync::SemaphorePermit;
use tokio::time::{Duration, Instant, timeout_at};

use super::budget::Api;
use super::error::Failed;
use super::gh::{Gh, NoLogin};
use super::line::{Line, Whose};
use super::login::{Held, Unknown, gh_is_refused, no_login, own_is_refused, whose};
use crate::domain::Person;
use crate::secrets::Secret;

/// After a problem of `gh`. It may be over by itself, such as a locked keyring.
const PAUSE: Duration = Duration::from_secs(60);

/// Why there is no login to send with.
#[derive(Clone, Debug)]
pub(super) enum Locked {
    /// `gh` has the login of somebody else now.
    Other(String),
    Failed(Failed),
}

impl Locked {
    pub fn for_read(self) -> Failed {
        match self {
            Self::Other(text) => Failed::Login(text),
            Self::Failed(error) => error,
        }
    }

    /// The change was the user's, and it isn't made in another name.
    pub fn for_change(self) -> Failed {
        match self {
            Self::Other(text) => Failed::NotSent(text),
            Self::Failed(error) => error.before_change(),
        }
    }
}

#[derive(Clone)]
enum State {
    Good,
    /// GitHub refused the token, and nobody has asked `gh` for a new one yet.
    Expired {
        /// The user wants to know whether GitHub still refuses the same one.
        may_be_same: bool,
    },
    /// `gh` had a problem. It is asked again after this time.
    Paused(Instant, Failed),
    /// Nobody tries again by itself: too many wrong logins block the right one.
    Closed {
        why: Locked,
        /// Whether GitHub refused the token itself.
        is_refused: bool,
    },
}

struct Now {
    held: Arc<Held>,
    state: State,
}

/// Who renews the login.
pub(super) struct ByGh {
    pub gh: Gh,
    /// Who has to be logged in there, if that matters.
    pub user: Option<String>,
}

pub(super) struct Keys {
    me: Person,
    /// `None` for a token that the user made.
    by_gh: Option<ByGh>,
    now: Mutex<Now>,
    /// Whoever holds this may ask `gh`.
    renewing: tokio::sync::Mutex<()>,
}

impl Keys {
    pub fn new(held: Held, by_gh: Option<ByGh>) -> Self {
        Self {
            me: held.owner.clone(),
            by_gh,
            now: Mutex::new(Now {
                held: Arc::new(held),
                state: State::Good,
            }),
            renewing: tokio::sync::Mutex::default(),
        }
    }

    pub fn me(&self) -> &Person {
        &self.me
    }

    pub fn token(&self) -> Secret {
        self.now().held.token.clone()
    }

    /// Waits for a turn, but not after `latest`, and returns it with the login to
    /// send with. If that was refused in the meantime, it isn't sent once more.
    pub async fn ready<'a>(
        &self,
        line: &'a Line,
        api: Api,
        who_waits: Whose,
        latest: Instant,
    ) -> Result<(Arc<Held>, SemaphorePermit<'a>), Locked> {
        loop {
            let held = self.current(line, who_waits, latest).await?;
            let turn = line.turn(api, who_waits, latest).await;
            let turn = turn.map_err(Locked::Failed)?;
            if self.is_good(&held) {
                return Ok((held, turn));
            }
        }
    }

    async fn current(
        &self,
        line: &Line,
        who_waits: Whose,
        latest: Instant,
    ) -> Result<Arc<Held>, Locked> {
        let (held, state) = {
            let now = self.now();
            (now.held.clone(), now.state.clone())
        };
        match state {
            State::Good => Ok(held),
            State::Closed { why, .. } => Err(why),
            State::Expired { .. } | State::Paused(..) => {
                self.renew(line, who_waits, &held, latest).await
            }
        }
    }

    /// Finds a new login after GitHub refused this one.
    async fn renew(
        &self,
        line: &Line,
        who_waits: Whose,
        refused: &Held,
        latest: Instant,
    ) -> Result<Arc<Held>, Locked> {
        let still_waits = || Locked::Failed(no_login(NoLogin::Waits, &line.host));
        let one = timeout_at(latest, self.renewing.lock()).await;
        let _one = one.map_err(|_| still_waits())?;
        let may_be_same = {
            let now = self.now();
            match &now.state {
                // Somebody else was faster.
                State::Good => return Ok(now.held.clone()),
                State::Closed { why, .. } => return Err(why.clone()),
                State::Paused(until, why) if Instant::now() < *until => {
                    return Err(Locked::Failed(why.clone()));
                }
                State::Paused(..) => false,
                State::Expired { may_be_same } => *may_be_same,
            }
        };
        let Some(ByGh { gh, user }) = &self.by_gh else {
            return Err(self.close(own_is_refused(&line.host)));
        };
        let token = match gh.login(&line.host, user.as_deref(), latest).await {
            Ok(token) => token,
            // It goes on, and whoever comes next asks for its answer.
            Err(NoLogin::Waits) => return Err(still_waits()),
            Err(why) => return Err(self.pause(no_login(why, &line.host))),
        };
        if token.expose() == refused.token.expose() && !may_be_same {
            return Err(self.close(gh_is_refused(&line.host)));
        }
        match whose(line, token, who_waits, latest).await {
            Ok((held, _)) if held.owner.id == self.me.id => {
                let held = Arc::new(held);
                *self.now() = Now {
                    held: held.clone(),
                    state: State::Good,
                };
                Ok(held)
            }
            Ok((held, _)) => Err(self.shut(
                Locked::Other(format!(
                    "gh is logged in as {} now, and no longer as {me}, so nothing was sent. \
                 Log in as {me} again with: gh auth login",
                    held.owner.name,
                    me = self.me.name
                )),
                true,
            )),
            Err(Unknown::Rejected) => Err(self.close(gh_is_refused(&line.host))),
            Err(Unknown::Other(error)) => Err(self.lock(error, true)),
        }
    }

    /// What to do with an error that isn't about a single request. `is_refused` says
    /// whether GitHub has refused the token that we have before.
    pub fn lock(&self, error: Failed, is_refused: bool) -> Locked {
        match error {
            Failed::Login(_) => self.shut(Locked::Failed(error), is_refused),
            // It can go on once this is over.
            other => Locked::Failed(other),
        }
    }

    /// GitHub refused even this new login.
    pub fn refuse(&self, refused: &Arc<Held>, host: &str) -> Locked {
        if Arc::ptr_eq(&self.now().held, refused) {
            return self.close(gh_is_refused(host));
        }
        let text = "The login of gh changed in the meantime. Try again.";
        Locked::Failed(Failed::NoAnswer(text.into()))
    }

    /// The user wants another try, perhaps with something changed on GitHub.
    pub fn try_again(&self) {
        let mut now = self.now();
        let is_refused = match now.state {
            State::Closed { is_refused, .. } => is_refused,
            State::Paused(..) => true,
            State::Good | State::Expired { .. } => return,
        };
        // An own token can't be renewed, so it can only be tried once more.
        now.state = if is_refused && self.by_gh.is_some() {
            State::Expired { may_be_same: true }
        } else {
            State::Good
        };
    }

    fn close(&self, text: String) -> Locked {
        self.shut(Locked::Failed(Failed::Login(text)), true)
    }

    fn shut(&self, why: Locked, is_refused: bool) -> Locked {
        let told = why.clone();
        self.now().state = State::Closed { why, is_refused };
        told
    }

    /// Says what `gh` said for a while, and doesn't ask it all the time.
    fn pause(&self, why: Failed) -> Locked {
        let why = match why {
            // The login isn't lost, so this doesn't end anything.
            Failed::Login(text) => Failed::NoAnswer(text),
            other => other,
        };
        self.now().state = State::Paused(Instant::now() + PAUSE, why.clone());
        Locked::Failed(why)
    }

    fn is_good(&self, held: &Arc<Held>) -> bool {
        let now = self.now();
        matches!(now.state, State::Good) && Arc::ptr_eq(&now.held, held)
    }

    /// GitHub refused this login, so the next request needs a new one.
    pub fn expire(&self, refused: &Arc<Held>) {
        let mut now = self.now();
        if Arc::ptr_eq(&now.held, refused) && matches!(now.state, State::Good) {
            now.state = State::Expired { may_be_same: false };
        }
    }

    fn now(&self) -> MutexGuard<'_, Now> {
        self.now.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
