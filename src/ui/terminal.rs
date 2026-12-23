//! Runs the [`App`] in the real terminal, and puts the terminal back in order
//! however it ends.

mod editing;

use std::ffi::OsStr;
use std::io::{self, Write, stdout};
use std::ops::RangeInclusive;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use std::{env, iter, panic, process, thread};

use crossterm::cursor::Show;
use crossterm::event::{
    self, DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, Event, MouseEventKind,
};
use crossterm::execute;
use crossterm::style::Print;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use jiff::Timestamp;
use jiff::tz::TimeZone;
use ratatui::Terminal;
use ratatui::backend::{Backend, CrosstermBackend};
use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};
use signal_hook::iterator::Signals;
use signal_hook::low_level::emulate_default_handler;

use super::app::{App, Effect, Scene};
use super::editor::{Edited, Editor};
use super::theme::Theme;
use crate::protocol::ToUi;
use crate::story_draft::EditedText;
use editing::{Gate, LOAN};

/// The age of the data changes even if nothing else does.
const REDRAW: Duration = Duration::from_secs(1);

/// Asks for clicks and the wheel, also far to the right in a wide window.
/// `EnableMouseCapture` would ask for every move as well.
const CLICKS_ON: &str = "\x1b[?1000h\x1b[?1006h";

/// How soon the keys are left to an editor that starts.
const POLL: Duration = Duration::from_millis(100);

const ISSUES: &str = "https://github.com/simobrusch/cruisectl/issues";

/// How long a stuck terminal may keep the program from ending.
const PATIENCE: Duration = Duration::from_millis(500);

/// Whatever makes the UI do something.
#[derive(Debug)]
pub enum Input {
    /// What the terminal sent, and when.
    Terminal(Event, Timestamp),
    Message(ToUi),
    /// The engine is gone.
    Disconnected,
    /// A restart started a new engine; its messages follow.
    NewEngine,
    /// The engine could not be restarted, and why, for the user.
    NotRestarted(String),
    /// This address could not be opened.
    NoBrowser(String),
    /// The terminal can no longer be read.
    Broken(io::Error),
    /// The program was asked to end by a signal.
    Ended,
}

/// Shows the app until the user quits. Blocks the thread.
///
/// Keys go through `sender` as well, so give a clone of it to whatever listens
/// to the engine. `on_effect` gets every effect except [`Effect::Quit`]. It
/// must not block, or the screen freezes.
pub fn run(
    app: App,
    sender: Sender<Input>,
    inputs: &Receiver<Input>,
    editor: &Editor,
    on_effect: impl FnMut(Effect),
) -> io::Result<()> {
    let mut app = app
        .with_theme(theme(env::var_os("NO_COLOR").as_deref()))
        .with_time_zone(TimeZone::system());
    // First, so that no signal can end the program before it cleans up.
    listen_for_signals(sender.clone(), end_program)?;
    let mut terminal = Terminal::new(CrosstermBackend::new(stdout()))?;
    // After `terminal`, so that it ends first: `terminal` writes when it is
    // dropped, which can hang.
    let mouse = app.uses_mouse();
    let _session = Session::start(mouse)?;
    let gate = Arc::new(Gate::default());
    read_events(sender, gate.clone());
    let mut drawn = None;
    let draw = |app: &App| draw(&mut terminal, app, &mut drawn);
    let edit = |about: &EditedText| editing::edit(editor, about, &gate, mouse);
    event_loop(&mut app, inputs, draw, edit, on_effect)
}

/// Usually only what has changed is written. Another scene is written in full,
/// because terminals disagree about the width of some characters, so parts of
/// the last scene could stay.
fn draw<B: Backend>(
    terminal: &mut Terminal<B>,
    app: &App,
    drawn: &mut Option<Scene>,
) -> Result<(), B::Error> {
    let scene = Some(app.scene());
    if *drawn != scene {
        // Not `clear`, which asks the terminal for the place of the cursor. The
        // answer would go to the thread that waits for keys.
        let size = terminal.size()?;
        terminal.resize(size.into())?;
        *drawn = scene;
    }
    terminal.draw(|frame| app.draw(frame, Timestamp::now()))?;
    Ok(())
}

/// See <https://no-color.org>: an empty value does not count.
fn theme(no_color: Option<&OsStr>) -> Theme {
    Theme::new(no_color.is_none_or(OsStr::is_empty))
}

/// Draws after every change and once a second.
fn event_loop(
    app: &mut App,
    inputs: &Receiver<Input>,
    mut draw: impl FnMut(&App) -> io::Result<()>,
    mut edit: impl FnMut(&EditedText) -> io::Result<Edited>,
    mut on_effect: impl FnMut(Effect),
) -> io::Result<()> {
    // When the editor had the keys, which then were for it.
    let mut away = None;
    loop {
        app.on_tick(Timestamp::now())
            .into_iter()
            .for_each(&mut on_effect);
        draw(app)?;
        let first = match next(inputs) {
            Ok(input) => input,
            Err(RecvTimeoutError::Timeout) => continue,
            Err(error @ RecvTimeoutError::Disconnected) => return Err(io::Error::other(error)),
        };
        // Everything that waits already is handled before the next drawing.
        for input in iter::once(first).chain(inputs.try_iter()) {
            if is_for_editor(&input, away.as_ref()) {
                continue;
            }
            for effect in handle(app, input)? {
                match effect {
                    Effect::Quit => return Ok(()),
                    Effect::Edit(about) => {
                        let start = Timestamp::now();
                        app.on_edited(edit(&about)?);
                        away = Some(start..=Timestamp::now());
                    }
                    effect => on_effect(effect),
                }
            }
        }
    }
}

fn is_for_editor(input: &Input, away: Option<&RangeInclusive<Timestamp>>) -> bool {
    let Input::Terminal(Event::Key(_) | Event::Mouse(_) | Event::Paste(_), at) = input else {
        return false;
    };
    away.is_some_and(|away| away.contains(at))
}

/// Waits for something to do, until it is time to draw again.
fn next(inputs: &Receiver<Input>) -> Result<Input, RecvTimeoutError> {
    let end = Instant::now() + REDRAW;
    loop {
        let left = end.saturating_duration_since(Instant::now());
        let input = inputs.recv_timeout(left)?;
        if !is_idle(&input) {
            return Ok(input);
        }
        // More may wait already, and then nobody would look at the time.
        if left.is_zero() {
            return Err(RecvTimeoutError::Timeout);
        }
    }
}

/// Whether nothing comes of it: some terminals report every move of the mouse.
fn is_idle(input: &Input) -> bool {
    let Input::Terminal(Event::Mouse(event), _) = input else {
        return false;
    };
    matches!(
        event.kind,
        MouseEventKind::Moved | MouseEventKind::Drag(_) | MouseEventKind::Up(_)
    )
}

/// Tells the app and returns what it wants done.
pub(super) fn handle(app: &mut App, input: Input) -> io::Result<Vec<Effect>> {
    match input {
        Input::Terminal(Event::Key(key), at) => return Ok(app.on_key(key, at)),
        Input::Terminal(Event::Mouse(event), at) => return Ok(app.on_mouse(event, at)),
        Input::Terminal(Event::Paste(text), _) => app.on_paste(&text),
        Input::Terminal(Event::Resize(..), _) => app.on_resize(),
        Input::Terminal(..) => {}
        Input::Message(message) => app.on_message(message),
        Input::Disconnected => app.on_disconnect(),
        Input::NewEngine => app.on_new_engine(),
        Input::NotRestarted(why) => app.on_failed_restart(&why),
        Input::NoBrowser(address) => app.on_no_browser(&address),
        Input::Broken(error) => return Err(error),
        Input::Ended => {
            let last = app.on_end().into_iter();
            return Ok(last.chain([Effect::Quit]).collect());
        }
    }
    Ok(Vec::new())
}

/// Passes on what the terminal sends, until nobody listens any more.
fn read_events(sender: Sender<Input>, gate: Arc<Gate>) {
    thread::spawn(move || {
        loop {
            gate.pass();
            // Without a limit, it would read the first key of an editor.
            let input = match event::poll(POLL)
                .and_then(|is_there| is_there.then(event::read).transpose())
            {
                Ok(None) => continue,
                Ok(Some(event)) => Input::Terminal(event, Timestamp::now()),
                Err(error) => Input::Broken(error),
            };
            let broken = matches!(input, Input::Broken(_));
            if sender.send(input).is_err() || broken {
                gate.close();
                return;
            }
        }
    });
}

/// Ends the UI in the normal way when it is told to stop or its terminal is
/// closed. `end` has to end the program if that is not enough.
fn listen_for_signals(sender: Sender<Input>, end: impl Fn(i32) + Send + 'static) -> io::Result<()> {
    LOAN.watch()?;
    let mut signals = Signals::new([SIGINT, SIGTERM, SIGHUP])?;
    thread::spawn(move || {
        // Some editors leave Ctrl+C to the terminal, which tells all programs.
        let is_meant = |signal: &i32| *signal != SIGINT || !LOAN.is_for_editor();
        on_signals(signals.forever().filter(is_meant), &sender, end);
    });
    Ok(())
}

/// The first signal is a request. A second one means that the UI is stuck, and
/// so does a first one that nobody receives any more.
fn on_signals(signals: impl IntoIterator<Item = i32>, sender: &Sender<Input>, end: impl Fn(i32)) {
    for (index, signal) in signals.into_iter().enumerate() {
        if index > 0 || sender.send(Input::Ended).is_err() {
            end(signal);
        }
    }
}

/// Ends the program as the signal does without the UI.
fn end_program(signal: i32) {
    within(PATIENCE, restore);
    if emulate_default_handler(signal).is_err() {
        process::exit(1);
    }
}

/// Runs the step, but does not wait longer than `limit` for it. Writing to a
/// terminal that is paused or in use can take forever.
fn within(limit: Duration, step: impl FnOnce() + Send + 'static) {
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
static ACTIVE: Mutex<bool> = Mutex::new(false);

fn active() -> MutexGuard<'static, bool> {
    ACTIVE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The terminal belongs to the UI as long as this exists.
struct Session;

impl Session {
    /// `mouse` is whether the terminal should send clicks.
    fn start(mouse: bool) -> io::Result<Self> {
        let mut active = active();
        enable_raw_mode()?;
        *active = true;
        drop(active);
        let session = Self;
        enter(&mut stdout(), mouse)?;
        Ok(session)
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        restore();
    }
}

fn restore() {
    let mut active = active();
    if take_back_keys(&mut active) {
        let _ = leave(&mut stdout());
    }
}

/// The first half of leaving the UI's state; returns whether it was in it.
/// Writing can hang, so that comes after this. If the terminal is gone, there is
/// nobody left to tell, and one failure must not keep the other half from
/// running.
fn take_back_keys(active: &mut bool) -> bool {
    let was_active = std::mem::take(active);
    if was_active {
        let _ = disable_raw_mode();
    }
    was_active
}

fn enter(out: &mut impl Write, mouse: bool) -> io::Result<()> {
    execute!(out, EnterAlternateScreen, EnableBracketedPaste)?;
    if mouse {
        execute!(out, Print(CLICKS_ON))?;
    }
    Ok(())
}

fn leave(out: &mut impl Write) -> io::Result<()> {
    // The mouse too if it was never on, which does no harm.
    execute!(
        out,
        DisableMouseCapture,
        DisableBracketedPaste,
        LeaveAlternateScreen,
        Show
    )
}

/// From now on, a panic in any thread gives the terminal back, says where it
/// happened and ends the program. Call this before threads start and before
/// [`run`].
pub fn end_on_panic() {
    on_panic(crash);
}

/// Hands a text about every panic, in any thread, to `end`. The message of the
/// panic itself is left out, since it can hold any data.
fn on_panic(end: impl Fn(String) + Send + Sync + 'static) {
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

#[cfg(test)]
mod tests;
