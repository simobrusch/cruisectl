//! One running program and its screen. All workers share one thread, so none of
//! them may work for long without a pause.

use std::future::ready;
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::{mpsc, watch};
use tokio::task::yield_now;
use tokio::time::{Instant, sleep_until};
use uuid::Uuid;

use super::desk::History;
use super::pace::{Piece, Turn};
use super::painter::Painter;
use super::signals::Signals;
use super::viewers::Viewers;
use super::watch::Watch;
use super::{Told, pty_size};
use crate::domain::SessionState;
use crate::protocol::{HISTORY_PAGE, Input, Signal};
use crate::pty::{Ended, Running};
use crate::terminal::{
    Effect, MouseAction, Paste, Press, Screen, View, encode_focus, encode_key, encode_paste,
};

/// Whoever waited longer for something to do is not busy.
const IDLE: Duration = Duration::from_millis(1);

pub enum Command {
    Input {
        client: Uuid,
        input: Input,
    },
    History {
        client: Uuid,
        before: u64,
        count: usize,
    },
    Reset,
    #[cfg(test)]
    Crash,
}

pub struct Worker {
    pub id: Uuid,
    pub is_shell: bool,
    pub running: Arc<Running>,
    pub screen: Screen,
    pub commands: mpsc::Receiver<Command>,
    pub viewers: watch::Receiver<Viewers>,
    /// How many bytes the history may have.
    pub budget: watch::Receiver<usize>,
    pub told: Arc<watch::Sender<Told>>,
    pub watch: Watch,
    pub painter: Painter,
    pub signals: Signals,
    pub output: Output,
    /// The emulator crashed.
    pub is_broken: bool,
    #[cfg(test)]
    pub steps: Steps,
}

/// What the sessions did one after the other, for tests that must not look at
/// the clock.
#[cfg(test)]
#[derive(Clone, Default)]
pub struct Steps(Arc<std::sync::Mutex<Vec<(Uuid, Step)>>>);

#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    TurnOver,
    Input,
}

#[cfg(test)]
impl Steps {
    fn add(&self, session: Uuid, step: Step) {
        self.0.lock().expect("no panic").push((session, step));
    }

    /// Those since the last call.
    pub fn take(&self) -> Vec<(Uuid, Step)> {
        std::mem::take(&mut *self.0.lock().expect("no panic"))
    }
}

/// Output on its way to the screen.
pub struct Output {
    /// The last piece, and how much of it the screen has.
    waiting: Vec<u8>,
    taken: usize,
    piece: Piece,
    turn: Turn,
    turn_began: Instant,
    /// Whether nothing more comes.
    is_over: bool,
}

/// How it ended, unless someone stopped it, and the last view.
pub type End = (SessionState, Arc<View>);

impl Output {
    pub fn new(turn: Turn) -> Self {
        Self {
            waiting: Vec::new(),
            taken: 0,
            piece: Piece::default(),
            turn,
            turn_began: Instant::now(),
            is_over: false,
        }
    }

    fn has_more(&self) -> bool {
        self.taken < self.waiting.len()
    }

    fn is_turn_over(&self) -> bool {
        self.turn_began.elapsed() >= self.turn.length()
    }

    fn waited(&mut self, since: Instant) {
        if since.elapsed() > IDLE {
            self.turn.set_busy(false);
            self.turn_began = Instant::now();
        }
    }

    /// Lets the others work.
    async fn end_turn(&mut self) {
        self.turn.set_busy(true);
        yield_now().await;
        self.turn_began = Instant::now();
    }
}

impl Worker {
    pub async fn run(mut self) -> End {
        let ended = loop {
            if self.output.is_turn_over() {
                #[cfg(test)]
                self.steps.add(self.id, Step::TurnOver);
                self.output.end_turn().await;
            }
            let start = Instant::now();
            let timer = self.timer();
            tokio::select! {
                // What the user does comes first, and output last.
                biased;
                Ok(()) = self.viewers.changed() => self.adapt(),
                Some(command) = self.commands.recv() => self.obey(command),
                Ok(()) = self.budget.changed() => {
                    let budget = *self.budget.borrow_and_update();
                    self.screen.set_history_budget(budget);
                }
                () = sleep_until(timer.unwrap_or(start)), if timer.is_some() => self.look(),
                () = self.watch.searched() => self.tell(),
                () = ready(()), if self.output.has_more() => self.work(),
                piece = self.running.read(), if !self.output.is_over => {
                    self.output.waited(start);
                    match piece {
                        Some(piece) => {
                            self.output.waiting = piece;
                            self.output.taken = 0;
                            self.work();
                        }
                        None => self.output.is_over = true,
                    }
                }
                ended = self.running.wait(), if self.output.is_over => break Some(ended),
            }
            if self.is_broken {
                break None;
            }
        };
        self.signals.pass_on_last(self.id, &self.viewers.borrow());
        let view = self.painter.view(&mut self.screen);
        (state_after(ended, self.is_shell), view)
    }

    /// When something is due that only depends on the time.
    fn timer(&self) -> Option<Instant> {
        let is_seen = !self.viewers.borrow().is_empty();
        let view = self.painter.next_view().filter(|_| is_seen);
        let times = [
            view,
            self.painter.end_of_update(),
            self.watch.next_check(),
            self.signals.next(),
        ];
        times.into_iter().flatten().min()
    }

    fn look(&mut self) {
        self.painter.end_update(&mut self.screen);
        self.watch.check(&mut self.screen);
        self.tell();
        let now = Instant::now();
        let viewers = self.viewers.borrow();
        self.signals.pass_on(self.id, &viewers, now);
        if !viewers.is_empty() && self.painter.next_view().is_some_and(|next| next <= now) {
            let view = self.painter.view(&mut self.screen);
            viewers.tell_all(self.id, |mail| mail.view = Some(Arc::clone(&view)));
        }
    }

    /// Someone came, left, was typed in or has another size.
    fn adapt(&mut self) {
        // Whoever came needs a view, also if nothing has changed.
        self.painter.has_changed();
        let wishes = self
            .viewers
            .borrow_and_update()
            .wishes()
            .map(|(size, colors)| {
                self.screen.set_colors(colors.clone());
                size
            });
        let before = self.screen.program_size();
        if let Some(size) = wishes
            && size != self.screen.size()
        {
            let effects = self.screen.resize(size);
            self.cause(effects);
        }
        let size = self.screen.program_size();
        if size != before
            && let Err(error) = self.running.resize(pty_size(size))
        {
            tracing::warn!("could not resize a terminal: {}", error.kind());
        }
    }

    /// Feeds the screen until the turn is over.
    fn work(&mut self) {
        self.watch.wrote();
        while self.output.has_more() {
            let output = &mut self.output;
            let end = (output.taken + output.piece.size()).min(output.waiting.len());
            let start = Instant::now();
            let effects = self.screen.feed(&output.waiting[output.taken..end]);
            output.piece.took(start.elapsed());
            output.taken = end;
            self.cause(effects);
            if self.output.is_turn_over() {
                break;
            }
        }
        self.painter.took_output(&self.screen);
        self.tell();
    }

    fn cause(&mut self, effects: Vec<Effect>) {
        let mut is_broken = false;
        for effect in effects {
            match effect {
                // A program that doesn't read has to do without.
                Effect::Answer(answer) => drop(self.running.write(&answer)),
                Effect::Bell => self.signals.add(Signal::Bell),
                Effect::Attention(text) => self.signals.add(Signal::Attention(text)),
                Effect::Report(report) => self.watch.reported(report),
                Effect::CopyRequest(text) => self.signals.add(Signal::Copy(text)),
                Effect::CopyTooLong => self.signals.add(Signal::CopyTooLong),
                Effect::Broken => is_broken = true,
            }
        }
        self.is_broken |= is_broken;
        let viewers = self.viewers.borrow();
        self.signals.pass_on(self.id, &viewers, Instant::now());
    }

    fn tell(&self) {
        let (state, since) = (self.watch.state(), self.watch.unwatched_since());
        self.told.send_if_modified(|told| told.set(state, since));
    }

    fn obey(&mut self, command: Command) {
        match command {
            Command::Input { client, input } => self.input(client, input),
            Command::Reset => {
                self.screen.reset_input();
                self.painter.has_changed();
            }
            #[cfg(test)]
            Command::Crash => panic!("a crash for a test"),
            Command::History {
                client,
                before,
                count,
            } => {
                let history = History {
                    before,
                    page: self.screen.history(before, count.min(HISTORY_PAGE)),
                };
                let viewers = self.viewers.borrow();
                viewers.tell(self.id, client, |mail| mail.history = Some(history));
            }
        }
    }

    fn input(&mut self, client: Uuid, input: Input) {
        #[cfg(test)]
        self.steps.add(self.id, Step::Input);
        let is_typed = is_typed(&input);
        let modes = self.screen.modes();
        let bytes = match input {
            Input::Key(key) => encode_key(key, modes),
            Input::Mouse(mouse) => self.screen.mouse(mouse).unwrap_or_default(),
            Input::Focus(has_focus) => encode_focus(has_focus, modes).unwrap_or_default(),
            Input::Paste {
                number,
                text,
                confirmed,
            } => match encode_paste(&text, modes) {
                Paste::Ready(bytes) => bytes,
                Paste::AskFirst(bytes) if confirmed => bytes,
                Paste::AskFirst(_) => {
                    let viewers = self.viewers.borrow();
                    return viewers.tell(self.id, client, |mail| {
                        mail.ask_paste.push_back(number);
                    });
                }
                Paste::TooLong => return self.refuse(client, super::TOO_LONG),
            },
        };
        if bytes.is_empty() {
            return;
        }
        if let Err(error) = self.running.write(&bytes) {
            return self.refuse(client, &error.to_string());
        }
        if is_typed {
            self.watch.typed();
            self.tell();
        }
    }

    fn refuse(&self, client: Uuid, why: &str) {
        let viewers = self.viewers.borrow();
        viewers.tell(self.id, client, |mail| mail.refused = Some(why.into()));
    }
}

/// Whether the user did something with the program, and didn't just move the
/// mouse or let go of a key.
pub fn is_typed(input: &Input) -> bool {
    match input {
        Input::Key(key) => key.press != Press::Up,
        Input::Paste { .. } => true,
        Input::Mouse(mouse) => matches!(mouse.action, MouseAction::Press(_)),
        Input::Focus(_) => false,
    }
}

/// Without an end, the screen broke. The user's shell has done nothing wrong if
/// its last program failed.
fn state_after(ended: Option<Ended>, is_shell: bool) -> SessionState {
    let why = match ended {
        None => super::BROKEN.into(),
        Some(Ended::Code(code)) if code == 0 || is_shell => return SessionState::Finished,
        Some(Ended::Code(code)) => format!("It ended with code {code}."),
        Some(Ended::Signal(signal)) => format!("Signal {signal} ended it."),
    };
    SessionState::Failed(why)
}
