//! Texts on their way to a program. The engine asks about one if the program has
//! changed what it wants meanwhile, and then the user has to see the right one.

use std::collections::VecDeque;

/// An answer that comes later than after so many more texts is rare enough to
/// let the user paste again.
const MOST: usize = 8;

#[derive(Debug, Default)]
pub(super) struct Pasted {
    texts: VecDeque<(u64, String)>,
    last: u64,
}

impl Pasted {
    /// Returns the number of the text.
    pub fn add(&mut self, text: &str) -> u64 {
        self.last += 1;
        self.texts.push_back((self.last, text.into()));
        if self.texts.len() > MOST {
            self.texts.pop_front();
        }
        self.last
    }

    pub fn take(&mut self, number: u64) -> Option<String> {
        let mut texts = self.texts.iter();
        let place = texts.position(|(other, _)| *other == number)?;
        self.texts.remove(place).map(|(_, text)| text)
    }

    pub fn forget(&mut self) {
        self.texts.clear();
    }
}
