//! Lends the terminal to the user's editor and takes it back, whatever the
//! editor did to it.

use std::io::{self, stdin, stdout};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, LazyLock, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use crossterm::terminal::enable_raw_mode;
use rustix::termios::{OptionalActions, Termios, tcgetattr, tcsetattr};
use signal_hook::consts::SIGINT;
use signal_hook::flag;

use super::lifecycle::{Modes, active, enter, leave, restore};
use crate::ui::editor::{Edited, Editor, What};

/// How long our other threads may take.
const PATIENCE: Duration = Duration::from_secs(2);
const NO_TERMINAL: &str = "The terminal is busy, so the editor wasn't started. Try again.";

/// The terminal, as long as the editor has it.
pub(super) static LOAN: LazyLock<Loan> = LazyLock::new(Loan::default);

/// Says for whom a Ctrl+C is that the terminal sends to all programs in it.
#[derive(Default)]
pub(super) struct Loan {
    is_lent: AtomicBool,
    /// Whether there was one that the thread for signals hasn't seen yet. On a
    /// busy computer, the editor can have ended by then.
    caught: Arc<AtomicBool>,
}

impl Loan {
    /// Call this before the thread for signals starts to listen.
    pub fn watch(&self) -> io::Result<()> {
        flag::register(SIGINT, self.caught.clone()).map(drop)
    }

    /// For the thread for signals, at each Ctrl+C: whether the editor got it.
    pub fn is_for_editor(&self) -> bool {
        let is_lent = self.is_lent.load(Ordering::SeqCst);
        self.caught.store(false, Ordering::SeqCst);
        is_lent
    }

    fn begin(&self) {
        self.is_lent.store(true, Ordering::SeqCst);
    }

    /// Waits until the last Ctrl+C for the editor was seen.
    fn end(&self, patience: Duration) {
        let start = Instant::now();
        while self.caught.load(Ordering::SeqCst) && start.elapsed() < patience {
            thread::sleep(Duration::from_millis(1));
        }
        self.is_lent.store(false, Ordering::SeqCst);
    }
}

/// Tells the thread that reads keys when to leave them to the editor.
#[derive(Default)]
pub(super) struct Gate {
    state: Mutex<State>,
    changed: Condvar,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum State {
    #[default]
    Reads,
    /// It should stop.
    Stops,
    Stopped,
    /// The thread has ended.
    Gone,
}

impl Gate {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn set(&self, state: State) {
        *self.state() = state;
        self.changed.notify_all();
    }

    /// For the reader, before it looks for the next key. Blocks while the keys
    /// are for the editor.
    pub fn pass(&self) {
        let mut state = self.state();
        if *state == State::Stops {
            *state = State::Stopped;
            self.changed.notify_all();
        }
        let stopped = |state: &mut State| *state == State::Stopped;
        let passed = self.changed.wait_while(state, stopped);
        drop(passed.unwrap_or_else(PoisonError::into_inner));
    }

    /// The UI has ended, so whatever is typed from now on is for the shell.
    /// Doesn't wait for the reader.
    pub fn leave(&self) {
        let mut state = self.state();
        if *state != State::Gone {
            *state = State::Stops;
        }
    }

    /// The reader has ended.
    pub fn close(&self) {
        self.set(State::Gone);
    }

    /// Returns once nobody reads keys any more, until the result is dropped.
    pub fn stop(&self, patience: Duration) -> Option<Stopped<'_>> {
        let mut state = self.state();
        if *state == State::Gone {
            return None;
        }
        *state = State::Stops;
        drop(state);
        let waits = |state: &mut State| *state == State::Stops;
        let waited = self
            .changed
            .wait_timeout_while(self.state(), patience, waits);
        let state = *waited.unwrap_or_else(PoisonError::into_inner).0;
        let stopped = Stopped(self);
        // Otherwise, dropping it lets the reader go on.
        (state == State::Stopped).then_some(stopped)
    }
}

pub(super) struct Stopped<'a>(&'a Gate);

impl Drop for Stopped<'_> {
    fn drop(&mut self) {
        let mut state = self.0.state();
        if *state != State::Gone {
            *state = State::Reads;
        }
        drop(state);
        self.0.changed.notify_all();
    }
}

/// Blocks until the editor ends. The outer error means that the terminal can't
/// be used any more.
pub(super) fn edit(editor: &Editor, what: What, gate: &Gate, modes: Modes) -> io::Result<Edited> {
    let Some(_stopped) = gate.stop(PATIENCE) else {
        return Ok(Edited::failed(NO_TERMINAL.into()));
    };
    LOAN.begin();
    restore();
    let usual = tcgetattr(stdin()).ok();
    let edited = editor.edit(what);
    let is_clean = edited.why.is_none();
    let back = take_back(usual.as_ref(), is_clean, modes);
    LOAN.end(PATIENCE);
    back?;
    Ok(edited)
}

/// As [`Session::start`](super::Session::start), but a crashed editor can have
/// left its own settings, which nobody may take for the usual ones.
fn take_back(usual: Option<&Termios>, is_clean: bool, modes: Modes) -> io::Result<()> {
    if let Some(usual) = usual {
        tcsetattr(stdin(), OptionalActions::Now, usual)?;
    }
    let mut active = active();
    if !is_clean {
        leave(&mut stdout())?;
    }
    enable_raw_mode()?;
    *active = true;
    enter(&mut stdout(), modes)
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicUsize;

    use super::*;

    #[test]
    fn the_reader_stops_for_the_editor_and_goes_on_afterwards() {
        let (gate, keys) = (Arc::new(Gate::default()), Arc::new(AtomicUsize::new(0)));
        let (theirs, read) = (gate.clone(), keys.clone());
        let reader = thread::spawn(move || {
            while read.load(Ordering::SeqCst) < 1_000_000 {
                theirs.pass();
                read.fetch_add(1, Ordering::SeqCst);
            }
            theirs.close();
        });

        let stopped = gate.stop(PATIENCE).expect("it stops");
        let before = keys.load(Ordering::SeqCst);
        thread::sleep(Duration::from_millis(30));
        assert_eq!(keys.load(Ordering::SeqCst), before);

        drop(stopped);
        keys.store(1_000_000, Ordering::SeqCst);
        reader.join().expect("it goes on");
    }

    /// The thread for signals may only look once the editor has ended.
    #[test]
    fn a_ctrl_c_of_the_editor_never_becomes_ours() {
        let loan = Loan::default();
        loan.begin();
        loan.caught.store(true, Ordering::SeqCst);
        thread::scope(|scope| {
            let end = scope.spawn(|| loan.end(PATIENCE));
            thread::sleep(Duration::from_millis(30));
            assert!(loan.is_for_editor());
            end.join().expect("it ends");
        });
        // The next one is for us.
        assert!(!loan.is_for_editor());
    }

    #[test]
    fn without_a_reader_that_stops_there_is_no_editor() {
        let gate = Gate::default();
        assert!(gate.stop(Duration::from_millis(1)).is_none());
        // It may go on.
        gate.pass();
        gate.close();
        assert!(gate.stop(PATIENCE).is_none());
    }
}
