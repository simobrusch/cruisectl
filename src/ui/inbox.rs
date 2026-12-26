//! Everything that the UI still has to handle. It stays small however long the
//! UI is busy, such as while the user is in an editor or the terminal is paused.

use std::collections::VecDeque;
use std::mem::discriminant;
use std::sync::mpsc::{RecvTimeoutError, SendError};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use super::terminal::Input;
use crate::protocol::ToUi;

#[derive(Debug, Default)]
struct Waiting {
    /// What the user and the system do. It never waits for the engine.
    first: VecDeque<Input>,
    engine: VecDeque<Input>,
    senders: usize,
    is_closed: bool,
}

#[derive(Debug, Default)]
struct Inbox {
    waiting: Mutex<Waiting>,
    changed: Condvar,
}

impl Inbox {
    fn lock(&self) -> MutexGuard<'_, Waiting> {
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[derive(Debug)]
pub struct Sender(Arc<Inbox>);

#[derive(Debug)]
pub struct Receiver(Arc<Inbox>);

/// It works like the channels of the standard library, but what is out of date
/// makes room for what is newer.
pub fn channel() -> (Sender, Receiver) {
    let inbox = Arc::<Inbox>::default();
    inbox.lock().senders = 1;
    (Sender(inbox.clone()), Receiver(inbox))
}

impl Sender {
    /// Never blocks. Fails if nobody receives any more.
    pub fn send(&self, input: Input) -> Result<(), SendError<Input>> {
        let mut waiting = self.0.lock();
        if waiting.is_closed {
            return Err(SendError(input));
        }
        match input {
            Input::Message(message) => add(&mut waiting.engine, message),
            Input::Disconnected
            | Input::NewEngine
            | Input::StartedEngine
            | Input::LateEngine
            | Input::NotRestarted(_) => {
                waiting.engine.push_back(input);
            }
            input => waiting.first.push_back(input),
        }
        self.0.changed.notify_one();
        Ok(())
    }
}

impl Clone for Sender {
    fn clone(&self) -> Self {
        self.0.lock().senders += 1;
        Self(self.0.clone())
    }
}

impl Drop for Sender {
    fn drop(&mut self) {
        self.0.lock().senders -= 1;
        self.0.changed.notify_all();
    }
}

impl Receiver {
    pub fn recv_timeout(&self, limit: Duration) -> Result<Input, RecvTimeoutError> {
        let is_idle = |waiting: &mut Waiting| {
            waiting.first.is_empty() && waiting.engine.is_empty() && waiting.senders > 0
        };
        let waited = self
            .0
            .changed
            .wait_timeout_while(self.0.lock(), limit, is_idle);
        let (mut waiting, _) = waited.unwrap_or_else(PoisonError::into_inner);
        let next = waiting.first.pop_front();
        match next.or_else(|| waiting.engine.pop_front()) {
            Some(input) => Ok(input),
            None if waiting.senders == 0 => Err(RecvTimeoutError::Disconnected),
            None => Err(RecvTimeoutError::Timeout),
        }
    }

    /// Everything that waits right now. What comes later is not a part of it, so
    /// it always ends.
    pub fn try_iter(&self) -> impl Iterator<Item = Input> + use<> {
        let mut waiting = self.0.lock();
        let first = std::mem::take(&mut waiting.first);
        first.into_iter().chain(std::mem::take(&mut waiting.engine))
    }
}

impl Drop for Receiver {
    fn drop(&mut self) {
        let mut waiting = self.0.lock();
        waiting.is_closed = true;
        waiting.first.clear();
        waiting.engine.clear();
    }
}

fn add(engine: &mut VecDeque<Input>, message: ToUi) {
    let message = match message {
        ToUi::View {
            session,
            whole: false,
            changes,
        } => {
            let old = take_last(engine, |old| is_view_of(old, session));
            let Some(ToUi::View {
                whole,
                changes: earlier,
                ..
            }) = old
            else {
                return engine.push_back(Input::Message(ToUi::View {
                    session,
                    whole: false,
                    changes,
                }));
            };
            ToUi::View {
                session,
                whole,
                changes: Box::new(earlier.then(*changes)),
            }
        }
        newer => {
            while take_last(engine, |old| replaces(&newer, old)).is_some() {}
            newer
        }
    };
    engine.push_back(Input::Message(message));
}

fn is_view_of(message: &ToUi, of: uuid::Uuid) -> bool {
    matches!(message, ToUi::View { session, .. } if *session == of)
}

/// Whether nobody needs the old message once the new one is there.
fn replaces(new: &ToUi, old: &ToUi) -> bool {
    match (new, old) {
        (ToUi::View { session, .. }, old) => is_view_of(old, *session),
        (
            ToUi::Signal { session, signal },
            ToUi::Signal {
                session: of,
                signal: before,
            },
        ) => session == of && discriminant(signal) == discriminant(before),
        (ToUi::Snapshot(_), ToUi::Snapshot(_) | ToUi::Synced { .. })
        | (ToUi::Synced { .. }, ToUi::Synced { .. }) => true,
        _ => false,
    }
}

/// Takes the last message like this out, but only if nothing came after it whose
/// place matters, such as an answer or the end of a session.
fn take_last(engine: &mut VecDeque<Input>, is_it: impl Fn(&ToUi) -> bool) -> Option<ToUi> {
    let can_pass = |input: &Input| {
        use ToUi::{Signal, Snapshot, Synced, View};
        matches!(
            input,
            Input::Message(Snapshot(_) | Synced { .. } | View { .. } | Signal { .. })
        )
    };
    let recent = (0..engine.len()).rev();
    let mut recent = recent.take_while(|index| can_pass(&engine[*index]));
    let index = recent.find(|index| match &engine[*index] {
        Input::Message(message) => is_it(message),
        _ => false,
    })?;
    match engine.remove(index) {
        Some(Input::Message(message)) => Some(message),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
