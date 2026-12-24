//! What the user does in an open terminal: keys, commands, pasting and the mouse.

use crossterm::event::{KeyEvent, MouseEvent, MouseEventKind};
use jiff::Timestamp;
use ratatui::layout::Position;

use super::questions::{Answer, Question};
use super::shown::was_before;
use super::{App, Effect};
use crate::clean::show_hidden;
use crate::protocol::{MAX_INPUT, Signal, ToEngine};
use crate::terminal::{Paste, encode_paste};
use crate::ui::Cmd;
use crate::ui::hits::Target;
use crate::ui::pane::Wish;
use crate::ui::pane::mouse::Pointed;
use crate::ui::screens::notice;
use crate::ui::text::clean;
use uuid::Uuid;

const DEAD: &str = "Nothing runs here any more. Press Esc to go back.";
const TOO_LONG: &str = "This text is too long to paste. Put it into a file instead.";
const NOT_PASTED: &str = "A text was not pasted. Please paste it again.";
const NOTHING_TO_COPY: &str = "There is nothing to copy here.";
pub(super) const NO_STORY: &str = "There is no story to open.";
const NO_UNDO_HERE: &str = "Go back to the list first to undo a change in Jira.";

fn sent(told: Vec<ToEngine>) -> Vec<Effect> {
    told.into_iter().map(Effect::Send).collect()
}

impl App {
    /// While typing, a key that leads nowhere isn't taken for a command either:
    /// it was meant for the program. Only the ways out work.
    pub(super) fn type_key(&mut self, event: KeyEvent, now: Timestamp) -> Vec<Effect> {
        let is_dead = self.is_pane_dead();
        let is_exact = self.panes.outer.has_exact_keys;
        let Some(pane) = &mut self.panes.open else {
            return Vec::new();
        };
        if !is_dead {
            return sent(pane.on_key(event, is_exact, now));
        }
        pane.on_dead_key(event, is_exact, now);
        match (pane.has_ended(), pane.is_typing()) {
            (true, true) => self.messages.inform(DEAD),
            (true, false) => self.panes.close(),
            _ => {}
        }
        Vec::new()
    }

    /// The program gets the end of each key that it saw, also after the user has
    /// left it.
    pub(super) fn on_key_up(&mut self, event: KeyEvent) -> Vec<Effect> {
        let is_dead = self.is_pane_dead();
        let is_exact = self.panes.outer.has_exact_keys;
        let pane = self.panes.open.as_mut().filter(|_| !is_dead);
        pane.map_or(Vec::new(), |pane| sent(pane.on_release(event, is_exact)))
    }

    /// The way out a second time goes to the program.
    pub(super) fn send_way_out(&mut self, event: KeyEvent, now: Timestamp) -> Option<Vec<Effect>> {
        let is_free = self.help.is_none() && self.dialogs.is_empty() && !self.is_pane_dead();
        let is_exact = self.panes.outer.has_exact_keys;
        let pane = self.panes.open.as_mut()?;
        if !is_free {
            pane.forget_way_out();
            return None;
        }
        pane.takes_back(event, is_exact, now).map(sent)
    }

    /// The user did something else than leaving.
    pub(super) fn forget_way_out(&mut self) {
        if let Some(pane) = &mut self.panes.open {
            pane.forget_way_out();
        }
    }

    pub(super) fn paste_into_pane(&mut self, text: &str) -> Vec<Effect> {
        if self.is_pane_dead() {
            self.messages.inform(DEAD);
            return Vec::new();
        }
        let Some(pane) = &mut self.panes.open else {
            return Vec::new();
        };
        if text.len() > MAX_INPUT {
            self.messages.fail(TOO_LONG);
            return Vec::new();
        }
        match encode_paste(text, pane.view().modes) {
            Paste::Ready(_) => {
                let number = self.panes.pasted.add(text);
                sent(pane.paste(number, text.into(), false))
            }
            Paste::AskFirst(_) => {
                self.ask_to_paste(text.into());
                Vec::new()
            }
            Paste::TooLong => {
                self.messages.fail(TOO_LONG);
                Vec::new()
            }
        }
    }

    /// The user has just pasted, so this comes before other questions, but
    /// after those about texts from before.
    fn ask_to_paste(&mut self, text: String) {
        let dialogs = self.dialogs.iter();
        let place = dialogs.take_while(|x| x.is_about_paste()).count();
        self.dialogs.insert(place, Question::paste(text).into());
    }

    /// The program has changed what it wants since the text was on its way.
    pub(super) fn on_ask_paste(&mut self, session: Uuid, number: u64) {
        if !self.panes.is_open(session) {
            return;
        }
        match self.panes.pasted.take(number) {
            Some(text) => self.ask_to_paste(text),
            None => self.messages.fail(NOT_PASTED),
        }
    }

    /// After a yes about a terminal.
    pub(super) fn settle_for_pane(&mut self, answer: Answer) -> Vec<Effect> {
        match answer {
            Answer::Paste(text) => self.paste_confirmed(text),
            Answer::Copy(session, text) => {
                self.panes.may_copy.insert(session, true);
                self.messages.inform(&format!("Copied {}.", amount(&text)));
                vec![Effect::Copy(text)]
            }
            Answer::Link(address) => {
                self.messages.inform("Opening the link in the browser.");
                vec![Effect::Browse(address)]
            }
            Answer::Stop(session) => self.stop_session(session),
            Answer::Act(..) | Answer::Shutdown(_) | Answer::Restart(_) | Answer::Story(_) => {
                Vec::new()
            }
        }
    }

    fn paste_confirmed(&mut self, text: String) -> Vec<Effect> {
        let is_dead = self.is_pane_dead();
        let pane = self.panes.open.as_mut().filter(|_| !is_dead);
        pane.map_or(Vec::new(), |pane| sent(pane.paste(0, text, true)))
    }

    /// Commands for a session: the open one, or the one in the list. `None` if it
    /// is a command for the screen.
    pub(super) fn run_on_session(&mut self, cmd: Cmd) -> Option<Vec<Effect>> {
        let session = self.current_session();
        let is_open = self.panes.open.is_some();
        match (cmd, session) {
            (Cmd::Stop, Some(_)) => self.ask_to_stop(),
            (Cmd::Story, Some(session)) => self.show_story(session),
            (Cmd::Stop, None) if self.has_list_of_sessions() => self.ask_to_stop(),
            (Cmd::Story, None) if self.has_list_of_sessions() => self.messages.inform(NO_STORY),
            _ if is_open => return Some(self.run_in_pane(cmd)),
            (Cmd::Open | Cmd::Type, Some(session)) => self.open_pane(session, cmd == Cmd::Type),
            _ => return None,
        }
        Some(Vec::new())
    }

    /// Commands for the open terminal while keys are for us.
    pub(super) fn run_in_pane(&mut self, cmd: Cmd) -> Vec<Effect> {
        match cmd {
            Cmd::Type | Cmd::Open if self.is_pane_dead() => self.messages.inform(DEAD),
            Cmd::Type | Cmd::Open => {
                if let Some(pane) = &mut self.panes.open {
                    pane.begin_typing();
                }
            }
            Cmd::Undo => self.messages.inform(NO_UNDO_HERE),
            Cmd::Reload => return self.reset_terminal(),
            _ => {
                let pane = self.panes.open.as_mut();
                let wish = pane.map(|pane| pane.on_cmd(cmd));
                return wish.map_or(Vec::new(), |wish| self.grant(wish, cmd));
            }
        }
        Vec::new()
    }

    fn reset_terminal(&mut self) -> Vec<Effect> {
        if self.is_pane_dead() {
            self.messages.inform(DEAD);
            return Vec::new();
        }
        let Some(session) = self.current_session() else {
            return Vec::new();
        };
        self.messages.inform("The terminal was reset.");
        vec![Effect::Send(ToEngine::ResetTerminal { session })]
    }

    fn grant(&mut self, wish: Wish, cmd: Cmd) -> Vec<Effect> {
        match wish {
            Wish::Say("") => {}
            Wish::Say(text) => self.messages.inform(text),
            Wish::Copy(text) if text.trim().is_empty() => self.messages.inform(NOTHING_TO_COPY),
            Wish::Copy(text) => {
                self.messages.inform(&format!("Copied {}.", amount(&text)));
                return vec![Effect::Copy(text)];
            }
            Wish::Link(address) => {
                let question = Question::link(address);
                self.dialogs.extend(question.map(Into::into));
            }
            Wish::Close => self.panes.close(),
            Wish::Nothing => {
                if let Some(text) = notice(cmd, false) {
                    self.messages.inform(&text);
                }
            }
        }
        Vec::new()
    }

    /// `None` if the event is for something else than the open terminal.
    pub(super) fn on_pane_mouse(
        &mut self,
        event: MouseEvent,
        now: Timestamp,
    ) -> Option<Vec<Effect>> {
        let area = self.panes.area.get();
        let place = Position::new(event.column, event.row);
        let pane = self.panes.open.as_mut()?;
        let is_down = matches!(event.kind, MouseEventKind::Down(_));
        if let MouseEventKind::Down(button) = event.kind {
            pane.let_go(button);
        }
        let is_mine = if is_down {
            area.contains(place)
        } else {
            pane.has_pointer(event.kind) || area.contains(place)
        };
        let is_covered = self.help.is_some() || self.dialog().is_some() || self.too_small.get();
        if !is_mine || is_covered {
            return None;
        }
        // The terminal may not have been there yet.
        let is_early = is_down && was_before(now, self.drawn_at.get());
        if is_early && !self.takes_early(place, now, false) {
            return Some(Vec::new());
        }
        if is_down {
            self.last_click = None;
            self.note = None;
            self.forget_keys();
            self.messages.drop_seen();
            if self.prompt.is_some() {
                self.leave_prompt();
            }
        }
        let is_dead = self.is_pane_dead();
        match self.panes.open.as_mut()?.on_mouse(event, area) {
            Pointed::Sent(_) if is_dead => Some(Vec::new()),
            Pointed::Sent(told) => Some(sent(told)),
            Pointed::Wish(wish) => Some(self.grant(wish, Cmd::Type)),
            Pointed::Nothing => None,
        }
    }

    pub(super) fn on_signal(&mut self, session: Uuid, signal: Signal) {
        let named = self.session_name(session);
        // A new shell isn't in the snapshot yet.
        let name = named.map_or("the program".to_string(), |(name, _)| name);
        match signal {
            // The user sees the program already.
            Signal::Bell => {}
            Signal::Attention(text) => self.tell_of_program(&format!("{name}: {}", clean(&text))),
            Signal::CopyTooLong => {
                let text = format!("A text of {name} is too long to copy.");
                self.tell_of_program(&text);
            }
            Signal::Copy(text) => match self.panes.may_copy.get(&session) {
                Some(true) => {
                    let text_size = amount(&text);
                    let note = format!("Copied {text_size} for {name}.");
                    self.messages.report(&note);
                    self.messages.on_tick(self.drawn_at.get());
                    self.panes.to_copy = Some(text);
                }
                Some(false) => {
                    let text = format!("Copied nothing, as you didn't allow it to {name}.");
                    self.tell_of_program(&text);
                }
                None => self.ask_to_copy(session, &name, text),
            },
        }
    }

    fn tell_of_program(&mut self, text: &str) {
        self.messages.pass_on(text);
        self.messages.on_tick(self.drawn_at.get());
    }

    /// One question at a time: another text must not take the place of the one
    /// that the user has read.
    fn ask_to_copy(&mut self, session: Uuid, name: &str, text: String) {
        let is_asked = |id| self.dialogs.iter().any(|x| x.is_about_copy_of(id));
        if !is_asked(session) {
            let question = Question::copy(session, name, text);
            self.dialogs.push_back(question.into());
        }
    }

    /// Asks before a program ends that still runs.
    pub(super) fn ask_to_stop(&mut self) {
        let session = self.current_session();
        let named = session.and_then(|id| Some((id, self.session_name(id)?)));
        match named {
            Some((_, (_, state))) if state.is_over() => {
                self.messages.inform("This has ended already.");
            }
            Some((id, (name, _))) => {
                let question = Question::stop(id, &name);
                self.dialogs.push_back(question.into());
            }
            None => self.messages.inform("There is nothing to stop."),
        }
    }

    fn stop_session(&mut self, session: Uuid) -> Vec<Effect> {
        self.messages.inform("Stopping...");
        vec![Effect::Send(ToEngine::StopSession { session })]
    }

    pub(super) fn say_how_to_paste(&mut self) {
        let Some(keys) = self.keys_for(Cmd::Type) else {
            return;
        };
        let text = format!("Press {keys} to type in the terminal, and then paste again.");
        let offer = Some(Target::Cmd(Cmd::Type));
        self.messages.inform_with(&text, offer);
    }
}

/// How much text it is, for a message.
pub(super) fn amount(text: &str) -> String {
    match (text.lines().count(), text.chars().count()) {
        (0 | 1, 1) => "1 character".into(),
        (0 | 1, characters) => format!("{characters} characters"),
        (lines, _) => format!("{lines} lines"),
    }
}

/// The lines of a text as the user may judge them, and whether any sign in it is
/// hidden.
pub(super) fn judged(text: &str) -> (Vec<String>, bool) {
    let shown = show_hidden(text);
    let is_odd = shown != text;
    (shown.lines().map(clean).collect(), is_odd)
}
