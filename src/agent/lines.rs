//! Cuts the output of a program into lines, however it arrives.

use std::mem;

/// In bytes.
pub(super) const MOST_LINE: usize = 1024 * 1024;

#[derive(Default)]
pub(crate) struct Lines {
    /// The line that isn't complete yet.
    open: Vec<u8>,
}

impl Lines {
    /// The lines that are complete with these bytes, without empty ones. One
    /// that is too long keeps just enough of its start to be recognized.
    pub fn take(&mut self, bytes: &[u8]) -> Vec<Vec<u8>> {
        let mut parts = bytes.split(|byte| *byte == b'\n');
        // There is always one, and nothing has ended it yet.
        let rest = parts.next_back().unwrap_or_default();
        let mut lines = Vec::new();
        for part in parts {
            self.keep(part);
            lines.extend(self.last());
        }
        self.keep(rest);
        lines
    }

    /// What is left when the output has ended.
    pub fn last(&mut self) -> Option<Vec<u8>> {
        let line = mem::take(&mut self.open);
        (!line.is_empty()).then_some(line)
    }

    fn keep(&mut self, part: &[u8]) {
        let room = (MOST_LINE + 1).saturating_sub(self.open.len());
        self.open.extend_from_slice(&part[..part.len().min(room)]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn half_a_line_waits() {
        let mut lines = Lines::default();

        assert!(lines.take(b"{\"type\":").is_empty());
        assert_eq!(lines.take(b"1}\n\n{\"a"), [b"{\"type\":1}"]);
        assert_eq!(
            lines.take(b"\":2}\n3\n"),
            [b"{\"a\":2}".to_vec(), b"3".to_vec()]
        );
        assert_eq!(lines.last(), None);
    }

    #[test]
    fn a_letter_may_arrive_in_two_parts() {
        let mut lines = Lines::default();
        let (start, end) = "ä\n".as_bytes().split_at(1);

        assert!(lines.take(start).is_empty());
        assert_eq!(lines.take(end), ["ä".as_bytes()]);
    }

    #[test]
    fn the_last_line_needs_no_end() {
        let mut lines = Lines::default();

        assert!(lines.take(b"last").is_empty());

        assert_eq!(lines.last().as_deref(), Some(&b"last"[..]));
        assert_eq!(lines.last(), None);
    }

    #[test]
    fn a_huge_line_is_cut() {
        let mut lines = Lines::default();
        let part = vec![b'a'; 300_000];
        for _ in 0..100 {
            assert!(lines.take(&part).is_empty());
            assert!(lines.open.capacity() <= 3 * MOST_LINE);
        }

        let found = lines.take(b"b\nnext\n");

        assert_eq!(found[0].len(), MOST_LINE + 1);
        assert_eq!(found[1..], [b"next"]);
    }
}
