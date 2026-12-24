//! The end of a text that may be endless.

use std::collections::VecDeque;

pub(crate) struct Tail {
    bytes: VecDeque<u8>,
    /// In bytes.
    most: usize,
    left_out: u64,
}

impl Tail {
    pub fn new(most: usize) -> Self {
        Self {
            bytes: VecDeque::new(),
            most,
            left_out: 0,
        }
    }

    pub fn add(&mut self, piece: &[u8]) {
        let kept = &piece[piece.len().saturating_sub(self.most)..];
        let surplus = (self.bytes.len() + kept.len()).saturating_sub(self.most);
        self.bytes.drain(..surplus);
        self.bytes.extend(kept);
        let left_out = piece.len() - kept.len() + surplus;
        self.left_out = self.left_out.saturating_add(left_out as u64);
    }

    /// How many bytes came before those that are kept.
    pub fn left_out(&self) -> u64 {
        self.left_out
    }

    /// If something is left out, this begins with a whole line where it can.
    pub fn text(&self) -> String {
        let (first, second) = self.bytes.as_slices();
        let bytes = [first, second].concat();
        let is_end = |byte: &u8| *byte == b'\n';
        let start = bytes.iter().position(is_end).map_or(0, |end| end + 1);
        let is_cut = self.left_out > 0 && start < bytes.len();
        String::from_utf8_lossy(&bytes[if is_cut { start } else { 0 }..]).into_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_end_stays() {
        let mut tail = Tail::new(8);
        tail.add(b"one\n");
        assert_eq!((tail.text().as_str(), tail.left_out()), ("one\n", 0));

        tail.add(b"two\nthree");
        assert_eq!((tail.text().as_str(), tail.left_out()), ("three", 5));

        tail.add(b"a line that is too long");
        assert_eq!(tail.text(), "too long");
        assert_eq!(tail.left_out(), 5 + 8 + 15);
        assert!(tail.bytes.capacity() < 64);
    }

    #[test]
    fn a_letter_may_be_cut() {
        let mut tail = Tail::new(3);
        tail.add("ää".as_bytes());
        assert_eq!(tail.text(), "\u{fffd}ä");
    }
}
