//! Takes the terminal for the UI, and gives it back however the program ends.

use std::io::{self, Write, stdout};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::channel;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;
use std::{panic, process, thread};

use crossterm::cursor::{SetCursorStyle, Show};
use crossterm::event::{
    DisableBracketedPaste, DisableFocusChange, DisableMouseCapture, EnableBracketedPaste,
    EnableFocusChange, KeyboardEnhancementFlags, PopKeyboardEnhancementFlags,
    PushKeyboardEnhancementFlags,
};
use crossterm::execute;
use crossterm::style::Print;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};
use signal_hook::iterator::Signals;
use signal_hook::low_level::emulate_default_handler;

use super::Input;
use super::editing::LOAN;
use super::outer::{self, Answers};
use crate::ui::inbox::Sender;

/// Asks for clicks, drags and the wheel, also far to the right in a wide window.
/// `EnableMouseCapture` would ask for every move as well.
pub(super) const CLICKS_ON: &str = "\x1b[?1000h\x1b[?1002h\x1b[?1006h";

/// Keys that can be told apart, their end, and the character with Shift. Text
/// still comes as text.
pub(super) const EXACT_KEYS: KeyboardEnhancementFlags =
    KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES
        .union(KeyboardEnhancementFlags::REPORT_EVENT_TYPES)
        .union(KeyboardEnhancementFlags::REPORT_ALTERNATE_KEYS);

const ISSUES: &str = "https://github.com/simobrusch/cruisectl/issues";

/// How long a stuck terminal may keep the program from ending.
const PATIENCE: Duration = Duration::from_millis(500);

static ENDS_ON_CTRL_C: AtomicBool = AtomicBool::new(false);

/// From now on, a single Ctrl+C ends the program. Call this once the UI has closed
/// and the user knows what the program still waits for. Not before: a Ctrl+C right
/// after closing is for the shell, and would only cost the last panes.
pub fn end_on_ctrl_c() {
    ENDS_ON_CTRL_C.store(true, Ordering::SeqCst);
}

pub fn ends_on_ctrl_c() -> bool {
    ENDS_ON_CTRL_C.load(Ordering::SeqCst)
}

/// Ends the UI in the normal way when it is told to stop or its terminal is
/// closed. `end` has to end the program if that is not enough.
pub(super) fn listen_for_signals(
    sender: Sender,
    end: impl Fn(i32) + Send + 'static,
) -> io::Result<()> {
    LOAN.watch()?;
    let mut signals = Signals::new([SIGINT, SIGTERM, SIGHUP])?;
    thread::spawn(move || {
        // Some editors leave Ctrl+C to the terminal, which tells all programs.
        let is_meant = |signal: &i32| *signal != SIGINT || !LOAN.is_for_editor();
        on_signals(
            signals.forever().filter(is_meant),
            &sender,
            ends_on_ctrl_c,
            end,
        );
    });
    Ok(())
}

/// The first signal is a request. A second one means that the UI is stuck, and
/// so does a first one that nobody receives any more. Not a second one about a
/// closed terminal, since the shell and the system both tell of that.
pub(super) fn on_signals(
    signals: impl IntoIterator<Item = i32>,
    sender: &Sender,
    ends_on_ctrl_c: impl Fn() -> bool,
    end: impl Fn(i32),
) {
    let mut was_asked = false;
    for signal in signals {
        let is_again = std::mem::replace(&mut was_asked, true);
        let is_enough = match signal {
            SIGHUP => false,
            SIGINT => is_again || ends_on_ctrl_c(),
            _ => is_again,
        };
        if is_enough || (!is_again && sender.send(Input::Ended).is_err()) {
            end(signal);
        }
    }
}

/// Ends the program as the signal does without the UI.
pub(super) fn end_program(signal: i32) {
    within(PATIENCE, restore);
    if emulate_default_handler(signal).is_err() {
        process::exit(1);
    }
}

/// Runs the step, but does not wait longer than `limit` for it. Writing to a
/// terminal that is paused or in use can take forever.
pub(super) fn within(limit: Duration, step: impl FnOnce() + Send + 'static) {
    let (done, finished) = channel();
    thread::spawn(move || {
        step();
        // Nobody waits any more if it took too long.
        let _ = done.send(());
    });
    // Too late or not, there is nothing left to do.
    let _ = finished.recv_timeout(limit);
}

/// Whether the terminal is in the state of the UI. Leaving it twice would move
/// the cursor back over whatever was printed in between. The lock is held while
/// it changes, so that nobody ends the program halfway. Whoever also locks the
/// standard output has to lock this first.
pub(super) static ACTIVE: Mutex<bool> = Mutex::new(false);

pub(super) fn active() -> MutexGuard<'static, bool> {
    ACTIVE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The terminal belongs to the UI as long as this exists.
pub(super) struct Session;

impl Session {
    /// `mouse` is whether the terminal should send clicks.
    pub(super) fn start(mouse: bool) -> io::Result<(Self, Answers)> {
        let mut active = active();
        enable_raw_mode()?;
        *active = true;
        drop(active);
        let session = Self;
        let modes = Modes {
            mouse,
            ..Modes::default()
        };
        enter(&mut stdout(), modes)?;
        // On the other screen, so that an odd terminal writes nothing over the
        // text of the user.
        let term = std::env::var("TERM").ok();
        let answers = if outer::answers(term.as_deref()) {
            outer::ask(&mut stdout(), outer::PATIENCE)?
        } else {
            Answers::default()
        };
        if answers.outer.has_exact_keys {
            execute!(stdout(), PushKeyboardEnhancementFlags(EXACT_KEYS))?;
        }
        Ok((session, answers))
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        restore();
    }
}

pub(super) fn restore() {
    let mut active = active();
    if take_back_keys(&mut active) {
        let _ = leave(&mut stdout());
    }
}

/// The first half of leaving the UI's state; returns whether it was in it.
/// Writing can hang, so that comes after this. If the terminal is gone, there is
/// nobody left to tell, and one failure must not keep the other half from
/// running.
pub(super) fn take_back_keys(active: &mut bool) -> bool {
    let was_active = std::mem::take(active);
    if was_active {
        let _ = disable_raw_mode();
    }
    was_active
}

/// What the UI turns on in this terminal beside its screen.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Modes {
    /// Whether the terminal should send clicks.
    pub mouse: bool,
    /// Whether it can tell all keys apart.
    pub exact_keys: bool,
}

pub(super) fn enter(out: &mut impl Write, modes: Modes) -> io::Result<()> {
    execute!(
        out,
        EnterAlternateScreen,
        EnableBracketedPaste,
        EnableFocusChange
    )?;
    if modes.mouse {
        execute!(out, Print(CLICKS_ON))?;
    }
    if modes.exact_keys {
        // Each screen has keys of its own, so this comes after the other one.
        execute!(out, PushKeyboardEnhancementFlags(EXACT_KEYS))?;
    }
    Ok(())
}

pub(super) fn leave(out: &mut impl Write) -> io::Result<()> {
    // Also what was never on, which does no harm. The keys come before the
    // screen that they belong to goes.
    execute!(
        out,
        PopKeyboardEnhancementFlags,
        DisableMouseCapture,
        DisableFocusChange,
        DisableBracketedPaste,
        SetCursorStyle::DefaultUserShape,
        LeaveAlternateScreen,
        Show
    )
}

/// From now on, a panic in any thread gives the terminal back, says where it
/// happened and ends the program. Call this before threads start and before
/// [`run`](super::run).
pub fn end_on_panic() {
    on_panic(crash);
}

/// Hands a text about every panic, in any thread, to `end`. The message of the
/// panic itself is left out, since it can hold any data.
pub(super) fn on_panic(end: impl Fn(String) + Send + Sync + 'static) {
    panic::set_hook(Box::new(move |info| {
        let place = info.location().map(|place| format!(" at {place}"));
        let place = place.unwrap_or_default();
        end(format!(
            "cruisectl crashed{place}.\nPlease report it: {ISSUES}"
        ));
    }));
}

/// Ends the whole program: without one of its threads, the UI could only show
/// a frozen screen.
fn crash(text: String) {
    within(PATIENCE, move || {
        let mut active = active();
        let was_active = take_back_keys(&mut active);
        // Kept until the end, so that nothing is drawn over the text.
        let mut screen = stdout().lock();
        if was_active {
            let _ = leave(&mut screen);
        }
        // If nobody can read it, there is nobody left to tell.
        let _ = writeln!(io::stderr(), "{text}");
        process::exit(1);
    });
    process::exit(1);
}
