//! What waits to be sent to one client about the sessions that it has open.
//!
//! Each session has one place for each kind of news, and the newest takes it. So
//! nothing piles up for a client that is slow or has stopped reading.

use std::collections::{HashMap, VecDeque};
use std::mem;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use tokio::sync::Notify;
use uuid::Uuid;

use crate::protocol::{Signal, ToUi};
use crate::terminal::{Page, View};

/// Clones are the same desk.
#[derive(Clone, Default)]
pub struct Desk(Arc<Shared>);

#[derive(Default)]
struct Shared {
    /// Never locked for longer than a look.
    places: Mutex<Places>,
    has_mail: Notify,
}

#[derive(Default)]
struct Places {
    /// One for each open session.
    mail: HashMap<Uuid, Mail>,
    /// The sessions with something to send, in the order of their turns.
    turns: VecDeque<Uuid>,
    /// Why nothing came of the last message about a session that is not open.
    refused: Option<(Uuid, String)>,
}

/// News about one session.
#[derive(Default)]
pub struct Mail {
    pub refused: Option<String>,
    /// The text of a paste that the user has to agree to.
    pub ask_paste: Option<String>,
    pub view: Option<Arc<View>>,
    pub history: Option<History>,
    pub bell: bool,
    pub attention: Option<String>,
    /// Of a copied text, or that it was too long.
    pub copy: Option<Signal>,
    pub has_ended: bool,
    /// What the client shows now, once it has got something.
    sent: Option<Arc<View>>,
}

pub struct History {
    pub from: usize,
    pub lines: usize,
    pub page: Page,
}

/// Taken from the desk. Making a message of it can take a moment, so that
/// happens without the lock.
enum Letter {
    Message(ToUi),
    View {
        old: Option<Arc<View>>,
        new: Arc<View>,
    },
}

impl Desk {
    fn places(&self) -> MutexGuard<'_, Places> {
        let places = self.0.places.lock();
        places.unwrap_or_else(PoisonError::into_inner)
    }

    /// From now on there is a place for this session. The client starts with a
    /// whole view, also if it had the session open before.
    pub fn open(&self, session: Uuid) {
        self.places().mail.insert(session, Mail::default());
    }

    /// Returns whether it was open.
    pub fn close(&self, session: Uuid) -> bool {
        self.places().mail.remove(&session).is_some()
    }

    pub fn is_open(&self, session: Uuid) -> bool {
        self.places().mail.contains_key(&session)
    }

    pub fn opened(&self) -> Vec<Uuid> {
        self.places().mail.keys().copied().collect()
    }

    /// Does nothing if the client has closed the session.
    pub fn put(&self, session: Uuid, news: impl FnOnce(&mut Mail)) {
        let mut places = self.places();
        let Some(mail) = places.mail.get_mut(&session) else {
            return;
        };
        news(mail);
        if !places.turns.contains(&session) {
            places.turns.push_back(session);
        }
        drop(places);
        self.0.has_mail.notify_one();
    }

    /// The answer to a message that can't be followed. Only the last one counts, or
    /// typing into a session that has just ended would fill a queue.
    pub fn refuse(&self, session: Uuid, why: &str) {
        self.places().refused = Some((session, why.into()));
        self.0.has_mail.notify_one();
    }

    /// The next message. Each session has its turn, however much the others send.
    /// Giving up the wait loses nothing.
    pub async fn next(&self) -> ToUi {
        loop {
            if let Some(message) = self.take() {
                return message;
            }
            self.0.has_mail.notified().await;
        }
    }

    /// `None` if nothing waits.
    pub fn take(&self) -> Option<ToUi> {
        loop {
            let next = self.places().next();
            let (session, old, new) = match next? {
                (_, Letter::Message(message)) => return Some(message),
                (session, Letter::View { old, new }) => (session, old, new),
            };
            // Nothing to tell: the program drew the same once more.
            if old.as_ref() == Some(&new) {
                continue;
            }
            let whole = old.is_none();
            let changes = new.changes_since(&old.unwrap_or_default());
            return Some(ToUi::View {
                session,
                whole,
                changes: Box::new(changes),
            });
        }
    }
}

impl Places {
    fn next(&mut self) -> Option<(Uuid, Letter)> {
        if let Some((session, why)) = self.refused.take() {
            let message = ToUi::Refused { session, why };
            return Some((session, Letter::Message(message)));
        }
        while let Some(session) = self.turns.pop_front() {
            let letter = self.mail.get_mut(&session).and_then(|x| x.next(session));
            if let Some(letter) = letter {
                // There may be more.
                self.turns.push_back(session);
                return Some((session, letter));
            }
        }
        None
    }
}

impl Mail {
    /// The end comes last, since nothing may follow it.
    fn next(&mut self, session: Uuid) -> Option<Letter> {
        if let Some(why) = self.refused.take() {
            return Some(Letter::Message(ToUi::Refused { session, why }));
        }
        if let Some(shown) = self.ask_paste.take() {
            return Some(Letter::Message(ToUi::AskPaste { session, shown }));
        }
        if let Some(new) = self.view.take() {
            let old = self.sent.replace(Arc::clone(&new));
            return Some(Letter::View { old, new });
        }
        if let Some(History { from, lines, page }) = self.history.take() {
            return Some(Letter::Message(ToUi::History {
                session,
                from,
                lines,
                page,
            }));
        }
        if let Some(signal) = self.signal() {
            return Some(Letter::Message(ToUi::Signal { session, signal }));
        }
        let has_ended = mem::take(&mut self.has_ended);
        has_ended.then_some(Letter::Message(ToUi::SessionEnded { session }))
    }

    fn signal(&mut self) -> Option<Signal> {
        if mem::take(&mut self.bell) {
            return Some(Signal::Bell);
        }
        let attention = self.attention.take().map(Signal::Attention);
        attention.or_else(|| self.copy.take())
    }
}

#[cfg(test)]
mod tests;
