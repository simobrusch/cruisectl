//! Reads what must not be shown.

use std::fs::File;
use std::io;
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::{process, thread};

use rustix::termios::{OptionalActions, Termios, tcgetattr, tcsetattr};
use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};
use signal_hook::iterator::Signals;
use signal_hook::low_level::emulate_default_handler;

/// Who takes care of the terminal if a signal ends the program.
enum Owner {
    /// Nobody has to.
    Nobody,
    /// These were its settings before something was typed.
    Typing(File, Termios),
    /// It listens for signals itself.
    Ui,
}

static OWNER: Mutex<Owner> = Mutex::new(Owner::Nobody);
/// Whether someone listens. Nothing can end that, so it happens only once.
static LISTENS: OnceLock<()> = OnceLock::new();

fn owner() -> MutexGuard<'static, Owner> {
    OWNER.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Reads a line from the terminal without showing it. A signal that ends the
/// program meanwhile lets the terminal show again what is typed.
pub fn read_hidden() -> io::Result<String> {
    let terminal = File::open("/dev/tty")?;
    let settings = tcgetattr(&terminal)?;
    listen()?;
    *owner() = Owner::Typing(terminal, settings);
    let typed = rpassword::read_password();
    *owner() = Owner::Nobody;
    typed
}

/// From now on the UI ends the program after a signal.
pub fn leave_signals_to_ui() {
    *owner() = Owner::Ui;
}

fn listen() -> io::Result<()> {
    if LISTENS.set(()).is_err() {
        return Ok(());
    }
    let mut signals = Signals::new([SIGINT, SIGTERM, SIGHUP])?;
    thread::spawn(move || {
        for signal in signals.forever() {
            // Held until the end, so that nothing is hidden again.
            let owner = owner();
            match &*owner {
                Owner::Ui => continue,
                Owner::Typing(terminal, settings) => {
                    // If the terminal is gone, nobody misses it.
                    let _ = tcsetattr(terminal, OptionalActions::Now, settings);
                }
                Owner::Nobody => {}
            }
            if emulate_default_handler(signal).is_err() {
                process::exit(1);
            }
        }
    });
    Ok(())
}
