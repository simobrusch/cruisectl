//! Runs the [`App`] in the real terminal, and puts the terminal back in order
//! however it ends.

mod editing;
mod late;
mod lifecycle;
mod outer;
mod pace;
mod write;

use std::ffi::OsStr;
use std::io::{self, stdout};
use std::mem::ManuallyDrop;
use std::ops::RangeInclusive;
use std::sync::Arc;
use std::sync::mpsc::RecvTimeoutError;
use std::time::{Duration, Instant};
use std::{env, iter, thread};

use crossterm::event::{self, Event};
use jiff::Timestamp;
use jiff::tz::TimeZone;
use ratatui::Terminal;
use ratatui::backend::{Backend, CrosstermBackend};

use super::app::{App, Effect, Scene};
use super::editor::{Edited, Editor, What};
use super::inbox::{Receiver, Sender};
use super::theme::Theme;
use crate::protocol::ToUi;
use editing::Gate;
use late::Late;
use lifecycle::{Modes, Session, end_program, listen_for_signals};
pub use lifecycle::{end_on_ctrl_c, end_on_panic, ends_on_ctrl_c};
use pace::{Pace, next};

/// The age of the data changes even if nothing else does.
const REDRAW: Duration = Duration::from_secs(1);

/// How soon the keys are left to an editor that starts.
const POLL: Duration = Duration::from_millis(100);

/// How long a key waits that could be the start of a late answer. Programs take
/// `Esc` and a key soon after it for `Alt` with that key, Neovim within 50 ms. So
/// this has to be far shorter, or the two would come too close together.
const HOLD: Duration = Duration::from_millis(10);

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
    /// This window has started the engine.
    StartedEngine,
    /// The engine could not be restarted, and why, for the user.
    NotRestarted(String),
    /// This address could not be opened.
    NoBrowser(String),
    /// The arrangement of the panes could not be kept, and why.
    NotKept(String),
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
    sender: Sender,
    inputs: &Receiver,
    editor: &Editor,
    mut on_effect: impl FnMut(Effect),
) -> io::Result<()> {
    let app = app
        .with_theme(theme(env::var_os("NO_COLOR").as_deref()))
        .with_time_zone(TimeZone::system());
    // First, so that no signal can end the program before it cleans up.
    listen_for_signals(sender.clone(), end_program)?;
    // Dropping it would write to a terminal that may be gone, which panics. The
    // session shows the cursor again.
    let mut terminal = ManuallyDrop::new(Terminal::new(CrosstermBackend::new(stdout()))?);
    let mouse = app.uses_mouse();
    let (_session, answers) = Session::start(mouse)?;
    for key in answers.typed {
        // The receiver is here, so this can't fail.
        let _ = sender.send(Input::Terminal(Event::Key(key), Timestamp::now()));
    }
    let gate = Arc::new(Gate::default());
    read_events(sender, gate.clone(), answers.late);
    let modes = Modes {
        mouse,
        exact_keys: answers.outer.has_exact_keys,
    };
    let mut app = app.with_outer(answers.outer);
    let mut drawn = None;
    let mut shape = None;
    let draw = |app: &App| {
        draw(&mut terminal, app, &mut drawn)?;
        if shape != app.cursor_shape() {
            shape = app.cursor_shape();
            write::cursor(&mut stdout(), shape)?;
        }
        Ok(())
    };
    let edit = |what: What| editing::edit(editor, what, &gate, modes);
    let ended = event_loop(&mut app, inputs, draw, edit, |effect| match effect {
        // A terminal that can't take it says nothing either.
        Effect::Copy(text) => drop(write::copy(&mut stdout(), &text)),
        effect => on_effect(effect),
    });
    gate.leave();
    ended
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
    inputs: &Receiver,
    mut draw: impl FnMut(&App) -> io::Result<()>,
    mut edit: impl FnMut(What) -> io::Result<Edited>,
    mut on_effect: impl FnMut(Effect),
) -> io::Result<()> {
    // When the editor had the keys, which then were for it.
    let mut away = None;
    let mut pace = Pace::default();
    loop {
        let mut tick = |app: &mut App| {
            let effects = app.on_tick(Timestamp::now());
            effects.into_iter().for_each(&mut on_effect);
        };
        tick(app);
        draw(app)?;
        pace.has_drawn(Instant::now());
        // Only the drawing knows how much room there is for a program.
        tick(app);
        let mut first = match next(app, inputs) {
            Ok(input) => input,
            Err(RecvTimeoutError::Timeout) => continue,
            Err(error @ RecvTimeoutError::Disconnected) => return Err(io::Error::other(error)),
        };
        loop {
            // Everything that waits already is handled before the next drawing.
            for input in iter::once(first).chain(inputs.try_iter()) {
                if is_for_editor(&input, away.as_ref()) {
                    continue;
                }
                pace.note(&input);
                for effect in handle(app, input)? {
                    match effect {
                        Effect::Quit => return Ok(()),
                        Effect::Edit(about) => {
                            away = Some(lend(app, What::Story(&about), &mut edit)?);
                        }
                        Effect::EditPost(about) => {
                            away = Some(lend(app, What::Post(&about), &mut edit)?);
                        }
                        Effect::EditText(text) => {
                            let start = Timestamp::now();
                            app.on_edited_text(edit(What::Text(&text))?);
                            away = Some(start..=Timestamp::now());
                        }
                        effect => on_effect(effect),
                    }
                }
            }
            let rest = pace.rest(Instant::now());
            match rest.map(|rest| inputs.recv_timeout(rest)) {
                Some(Ok(input)) => first = input,
                // The next wait finds out if nobody is there any more.
                _ => break,
            }
        }
    }
}

/// Returns when the editor had the keys.
fn lend(
    app: &mut App,
    what: What,
    edit: &mut impl FnMut(What) -> io::Result<Edited>,
) -> io::Result<RangeInclusive<Timestamp>> {
    let start = Timestamp::now();
    app.on_edited(edit(what)?);
    Ok(start..=Timestamp::now())
}

fn is_for_editor(input: &Input, away: Option<&RangeInclusive<Timestamp>>) -> bool {
    let Input::Terminal(Event::Key(_) | Event::Mouse(_) | Event::Paste(_), at) = input else {
        return false;
    };
    away.is_some_and(|away| away.contains(at))
}

/// Tells the app and returns what it wants done.
pub(super) fn handle(app: &mut App, input: Input) -> io::Result<Vec<Effect>> {
    match input {
        Input::Terminal(Event::Key(key), at) => return Ok(app.on_key(key, at)),
        Input::Terminal(Event::Mouse(event), at) => return Ok(app.on_mouse(event, at)),
        Input::Terminal(Event::Paste(text), _) => return Ok(app.on_paste(&text)),
        Input::Terminal(Event::Resize(..), _) => app.on_resize(),
        Input::Terminal(Event::FocusGained, _) => app.on_focus(true),
        Input::Terminal(Event::FocusLost, _) => app.on_focus(false),
        Input::Message(message) => app.on_message(message),
        Input::Disconnected => app.on_disconnect(),
        Input::NewEngine => app.on_new_engine(),
        Input::StartedEngine => app.on_started_engine(),
        Input::NotRestarted(why) => app.on_failed_restart(&why),
        Input::NoBrowser(address) => app.on_no_browser(&address),
        Input::NotKept(why) => app.on_not_kept(&why),
        Input::Broken(error) => return Err(error),
        Input::Ended => {
            let last = app.on_end().into_iter();
            return Ok(last.chain([Effect::Quit]).collect());
        }
    }
    Ok(Vec::new())
}

/// Passes on what the terminal sends, until nobody listens any more.
fn read_events(sender: Sender, gate: Arc<Gate>, mut late: Option<Late>) {
    thread::spawn(move || {
        loop {
            gate.pass();
            let holds_a_key = late.as_ref().is_some_and(Late::holds_a_key);
            // Without a limit, it would read the first key of an editor.
            let limit = if holds_a_key { HOLD } else { POLL };
            let event =
                event::poll(limit).and_then(|is_there| is_there.then(event::read).transpose());
            let now = Timestamp::now();
            let events = match (event, &mut late) {
                (Ok(None), None) => continue,
                (Ok(None), Some(late)) => late.on_silence(now),
                (Ok(Some(event)), None) => vec![(event, now)],
                (Ok(Some(event)), Some(late)) => late.take(event, now),
                (Err(error), _) => {
                    let _ = sender.send(Input::Broken(error));
                    gate.close();
                    return;
                }
            };
            for (event, at) in events {
                if sender.send(Input::Terminal(event, at)).is_err() {
                    gate.close();
                    return;
                }
            }
        }
    });
}

#[cfg(test)]
mod tests;
