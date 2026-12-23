//! When to look at the screen again, and when to end an update of a program that
//! doesn't end it itself.

use std::sync::Arc;
use std::time::Duration;

use tokio::time::Instant;

use crate::terminal::{Screen, View};

/// Between two views, for smooth pictures without needless work.
const PAUSE: Duration = Duration::from_millis(8);
/// The pause is at least so many times as long as the last view took.
const SHARE: u32 = 10;
/// How long a program may hold back what it draws.
const UPDATE_LIMIT: Duration = Duration::from_millis(150);

pub struct Painter {
    /// Whether the last view is old.
    has_changed: bool,
    /// No view before this.
    next: Instant,
    /// The number of the open update and its end.
    update: Option<(u64, Instant)>,
}

impl Painter {
    pub fn new() -> Self {
        Self {
            has_changed: true,
            next: Instant::now(),
            update: None,
        }
    }

    pub fn has_changed(&mut self) {
        self.has_changed = true;
    }

    /// The screen has taken output.
    pub fn took_output(&mut self, screen: &Screen) {
        self.has_changed = true;
        let open = screen.open_update();
        if self.update.map(|(number, _)| number) != open {
            self.update = open.map(|number| (number, Instant::now() + UPDATE_LIMIT));
        }
    }

    /// When to make the next view. After a pause without changes, that is now.
    pub fn next_view(&self) -> Option<Instant> {
        self.has_changed.then_some(self.next)
    }

    pub fn end_of_update(&self) -> Option<Instant> {
        self.update.map(|(_, end)| end)
    }

    pub fn end_update(&mut self, screen: &mut Screen) {
        let now = Instant::now();
        if self.update.take_if(|(_, end)| *end <= now).is_some() {
            screen.end_update();
            self.has_changed = true;
        }
    }

    /// The one after a view that took so long.
    fn pause(took: Duration) -> Duration {
        PAUSE.max(took * SHARE)
    }

    pub fn view(&mut self, screen: &mut Screen) -> Arc<View> {
        let start = Instant::now();
        let view = Arc::new(screen.view());
        self.has_changed = false;
        self.next = start + Self::pause(start.elapsed());
        view
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terminal::Size;

    #[test]
    fn a_slow_view_is_followed_by_a_longer_pause() {
        let pause = |micros| Painter::pause(Duration::from_micros(micros));

        assert_eq!(pause(0), Duration::from_millis(8));
        assert_eq!(pause(800), Duration::from_millis(8));
        assert_eq!(pause(2_000), Duration::from_millis(20));
    }

    #[tokio::test(start_paused = true)]
    async fn views_have_a_pause_between_them_but_none_after_a_quiet_moment() {
        let size = Size {
            columns: 10,
            rows: 2,
        };
        let mut screen = Screen::new(size, 0);
        let mut painter = Painter::new();
        painter.view(&mut screen);
        assert_eq!(painter.next_view(), None);

        painter.has_changed();
        let wait = painter.next_view().expect("a view") - Instant::now();
        assert_eq!(wait, Duration::from_millis(8));

        tokio::time::advance(Duration::from_millis(8)).await;
        assert!(painter.next_view() <= Some(Instant::now()));
    }
}
