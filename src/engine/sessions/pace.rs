//! How the sessions share their one thread.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

/// How long all sessions together may work before each had its turn.
const ROUND: Duration = Duration::from_millis(10);
/// A turn is never shorter, or only changing turns would take the time.
const SHORTEST: Duration = Duration::from_millis(1);

/// In bytes.
const FIRST: usize = 128;
const SMALLEST: usize = 64;
const LARGEST: usize = 4 * 1024;
/// A piece that takes less may be followed by a larger one.
const FAST: Duration = Duration::from_micros(500);
/// And one that takes more by a smaller one.
const SLOW: Duration = Duration::from_millis(2);

/// How much output goes to the emulator at once. A few bytes can cost it a lot,
/// and nothing can interrupt it.
pub struct Piece(usize);

impl Default for Piece {
    fn default() -> Self {
        Self(FIRST)
    }
}

impl Piece {
    pub fn size(&self) -> usize {
        self.0
    }

    pub fn took(&mut self, time: Duration) {
        if time < FAST {
            self.0 = (self.0 * 2).min(LARGEST);
        } else if time > SLOW {
            self.0 = (self.0 / 4).max(SMALLEST);
        }
    }
}

/// How many sessions have more to do than fits in a turn. Clones count together.
#[derive(Clone, Default)]
pub struct Busy(Arc<AtomicUsize>);

/// The part of one session.
pub struct Turn {
    busy: Busy,
    is_busy: bool,
}

impl Turn {
    pub fn new(busy: Busy) -> Self {
        Self {
            busy,
            is_busy: false,
        }
    }

    pub fn length(&self) -> Duration {
        let busy = self.busy.0.load(Ordering::Relaxed).max(1);
        let busy = u32::try_from(busy).unwrap_or(u32::MAX);
        (ROUND / busy).max(SHORTEST)
    }

    pub fn set_busy(&mut self, is_busy: bool) {
        if is_busy && !self.is_busy {
            self.busy.0.fetch_add(1, Ordering::Relaxed);
        } else if !is_busy && self.is_busy {
            self.busy.0.fetch_sub(1, Ordering::Relaxed);
        }
        self.is_busy = is_busy;
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        self.set_busy(false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pieces_grow_while_they_are_fast_and_shrink_when_they_are_slow() {
        let mut piece = Piece::default();
        assert_eq!(piece.size(), FIRST);
        for _ in 0..20 {
            piece.took(Duration::ZERO);
        }
        assert_eq!(piece.size(), LARGEST);

        piece.took(Duration::from_millis(1));
        assert_eq!(piece.size(), LARGEST);
        piece.took(Duration::from_millis(50));
        assert_eq!(piece.size(), LARGEST / 4);
        for _ in 0..20 {
            piece.took(Duration::from_millis(50));
        }
        assert_eq!(piece.size(), SMALLEST);
    }

    #[test]
    fn busy_sessions_share_a_round() {
        let busy = Busy::default();
        let mut turns: Vec<Turn> = (0..20).map(|_| Turn::new(busy.clone())).collect();
        assert_eq!(turns[0].length(), ROUND);

        turns[0].set_busy(true);
        turns[0].set_busy(true);
        assert_eq!(turns[0].length(), ROUND);
        turns[1].set_busy(true);
        assert_eq!(turns[0].length(), ROUND / 2);
        for turn in &mut turns {
            turn.set_busy(true);
        }
        assert_eq!(turns[0].length(), SHORTEST);

        // A key may have to wait for a whole round.
        assert!(ROUND <= Duration::from_millis(10));
        turns.truncate(1);
        assert_eq!(turns[0].length(), ROUND);
    }
}
