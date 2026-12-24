//! Texts on their way to a program. The engine asks about one if the program has
//! changed what it wants meanwhile, and then the user has to see the right one.

use std::collections::VecDeque;

use uuid::Uuid;

/// An answer that comes later than after so many more texts is rare enough to
/// let the user paste again.
const MOST: usize = 8;

/// A text that the user is asked about.
#[derive(Debug, Clone)]
pub(super) struct Texts {
    pub text: String,
    /// Who gets it. Nobody has an ID yet if the shell is still starting.
    pub sessions: Vec<Uuid>,
    /// If it was on its way already.
    pub number: Option<u64>,
}

impl Texts {
    pub fn new(text: &str, sessions: Vec<Uuid>) -> Self {
        Self {
            text: text.into(),
            sessions,
            number: None,
        }
    }
}

#[derive(Debug)]
struct Sent {
    number: u64,
    text: String,
    /// Who got it and has not asked about it. Empty if the shell had no ID yet.
    sessions: Vec<Uuid>,
}

#[derive(Debug, Default)]
pub(super) struct Pasted {
    texts: VecDeque<Sent>,
    last: u64,
}

impl Pasted {
    /// Returns the number of the text.
    pub fn add(&mut self, text: &str, sessions: Vec<Uuid>) -> u64 {
        self.last += 1;
        self.texts.push_back(Sent {
            number: self.last,
            text: text.into(),
            sessions,
        });
        if self.texts.len() > MOST {
            self.texts.pop_front();
        }
        self.last
    }

    /// Several programs can ask about the same text, but each only once.
    pub fn take(&mut self, number: u64, session: Uuid) -> Option<String> {
        let place = self.texts.iter().position(|x| x.number == number)?;
        let sent = &mut self.texts[place];
        if !sent.sessions.is_empty() {
            let asks = sent.sessions.iter().position(|id| *id == session)?;
            sent.sessions.remove(asks);
        }
        if sent.sessions.is_empty() {
            return self.texts.remove(place).map(|sent| sent.text);
        }
        Some(sent.text.clone())
    }

    pub fn forget(&mut self) {
        self.texts.clear();
    }
}
