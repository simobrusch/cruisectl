//! Where a key press goes: the prompt, a question, the help or the screen.

use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use jiff::Timestamp;

use super::dialogs::Dialog;
use super::{App, Effect, Note, Unseen};
use crate::ui::command::{self, Cmd};
use crate::ui::key::{Key, as_everywhere, display};
use crate::ui::keymap::Press;
use crate::ui::screens::prompt::{Kind, Prompt, Typed};

/// Restarts a stopped engine if the action "Run again" has no key.
const RESTART_KEY: char = 'r';
/// Does the same everywhere, also where letters are text.
const RESTART_ANYWHERE: &str = "Ctrl+r";

impl App {
    /// `now` is when the key was pressed.
    pub fn on_key(&mut self, event: KeyEvent, now: Timestamp) -> Vec<Effect> {
        if event.kind == KeyEventKind::Release {
            return self.on_key_up(event);
        }
        self.note = None;
        self.made = None;
        self.last_click = None;
        // Esc is for the drag then, and for nothing else.
        if event.code == KeyCode::Esc && self.cancel_drag() {
            return Vec::new();
        }
        self.end_drag();
        if self.too_small.get() {
            self.forget_keys();
            self.forget_way_out();
            return self.on_unseen_key(as_everywhere(event));
        }
        self.unseen = Unseen::default();
        self.messages.drop_seen();
        if self.is_typing() {
            return self.type_key(event, now);
        }
        if let Some(effects) = self.send_way_out(event, now) {
            return effects;
        }
        let event = as_everywhere(event);
        if self.is_free_ctrl_c(event) {
            self.forget_keys();
            self.note = Some(Note::HowToQuit);
            return Vec::new();
        }
        if self.can_restart() && self.is_restart_anywhere(event) {
            self.forget_keys();
            return self.on_restart_key();
        }
        if let Some(prompt) = &mut self.prompt {
            let typed = prompt.on_key(event);
            return self.on_typed(typed);
        }
        if !self.dialogs.is_empty() {
            self.forget_keys();
            return self.on_dialog_key(event, now);
        }
        self.on_bound_key(event)
    }

    fn on_bound_key(&mut self, event: KeyEvent) -> Vec<Effect> {
        let restarts = self.can_restart() && self.is_restart_key(event);
        // The message line promises this key, whatever else it may mean.
        if restarts && self.keys_for(Cmd::Rerun).is_none() {
            return self.on_restart_key();
        }
        if self.takes_digit(event) {
            return Vec::new();
        }
        let pending = std::mem::take(&mut self.pending);
        let press = self.press(&pending, event);
        if press == Press::Nothing {
            self.count = None;
        }
        match press {
            Press::Run(cmd) => self.run_counted(cmd),
            Press::Wait(keys) => {
                self.pending = keys;
                Vec::new()
            }
            // The same promise, for a key after half a sequence.
            Press::Nothing if restarts => self.on_restart_key(),
            Press::Nothing if pending.is_empty() && is_plain(event, 'q') => {
                self.note = Some(Note::HowToQuit);
                Vec::new()
            }
            Press::Nothing => Vec::new(),
        }
    }

    /// In a window without room nothing can be seen, so nothing may happen,
    /// except that `:q` still quits.
    fn on_unseen_key(&mut self, event: KeyEvent) -> Vec<Effect> {
        let Some(prompt) = &mut self.unseen.prompt else {
            let pending = std::mem::take(&mut self.unseen.pending);
            match self.press(&pending, event) {
                Press::Run(Cmd::CommandPrompt) => {
                    self.unseen.prompt = Some(Prompt::new(Kind::Command, &[]));
                }
                Press::Wait(keys) => self.unseen.pending = keys,
                Press::Nothing if is_ctrl_c(event) || is_plain(event, 'q') => {
                    self.note = Some(Note::HowToQuit);
                }
                _ => {}
            }
            return Vec::new();
        };
        if is_ctrl_c(event) {
            self.note = Some(Note::HowToQuit);
            return Vec::new();
        }
        let typed = prompt.on_key(event);
        if typed == Typed::Changed {
            return Vec::new();
        }
        let prompt = self.unseen.prompt.take();
        let quits = prompt.is_some_and(|p| command::parse(p.text()) == Ok(Cmd::Quit));
        if typed == Typed::Submitted && quits {
            if self.has_text_at_risk() && !std::mem::replace(&mut self.unseen.was_warned, true) {
                self.note = Some(Note::QuitAgain);
                return Vec::new();
            }
            return self.quit();
        }
        Vec::new()
    }

    /// Whether this is Ctrl+C where the user gave it no meaning. In the prompt
    /// and in questions no key has a meaning of its own.
    fn is_free_ctrl_c(&self, event: KeyEvent) -> bool {
        let bound = self.prompt.is_none()
            && self.dialogs.is_empty()
            && [self.pending.as_slice(), &[]]
                .iter()
                .any(|pending| self.press(pending, event) != Press::Nothing);
        is_ctrl_c(event) && !bound
    }

    /// The user can give this key another meaning on the screens, but not in the
    /// prompt and in questions.
    fn is_restart_anywhere(&self, event: KeyEvent) -> bool {
        let is_it = event.code == KeyCode::Char('r') && event.modifiers == KeyModifiers::CONTROL;
        is_it && (self.takes_all_keys() || self.press(&[], event) == Press::Nothing)
    }

    /// Whether the keys of the screens don't work now.
    fn takes_all_keys(&self) -> bool {
        self.prompt.is_some() || !self.dialogs.is_empty()
    }

    fn is_restart_key(&self, event: KeyEvent) -> bool {
        match self.keys_for(Cmd::Rerun) {
            Some(_) => self.press(&[], event) == Press::Run(Cmd::Rerun),
            None => is_plain(event, RESTART_KEY),
        }
    }

    pub(super) fn press(&self, pending: &[Key], event: KeyEvent) -> Press {
        Key::from_event(event).map_or(Press::Nothing, |key| self.keymap.press(pending, key))
    }

    /// Pasted text counts only where text is typed.
    pub fn on_paste(&mut self, text: &str) -> Vec<Effect> {
        self.forget_way_out();
        if self.too_small.get() {
            return Vec::new();
        }
        if self.is_typing() {
            return self.paste_into_pane(text);
        }
        if let Some(prompt) = &mut self.prompt {
            prompt.insert(text);
            self.on_typed(Typed::Changed);
            return Vec::new();
        }
        match self.dialogs.front_mut() {
            Some(Dialog::Choices(choices)) => choices.on_paste(text),
            Some(Dialog::Sprint(sprint)) => sprint.on_paste(text),
            Some(Dialog::Ideas(ideas)) => ideas.on_paste(text),
            Some(Dialog::Form(form)) => form.on_paste(text),
            Some(Dialog::Agent(_)) => self.on_agent_paste(text),
            Some(Dialog::Typed(typed)) => typed.on_paste(text),
            Some(Dialog::Story(_)) => {
                self.on_form(|form| form.on_paste(text));
            }
            Some(Dialog::Post(_)) => {
                self.on_sheet(|sheet| sheet.on_paste(text));
            }
            None if self.panes.open().is_some() => self.say_how_to_paste(),
            _ => {}
        }
        Vec::new()
    }

    /// The first keys that run the command, as shown to the user.
    pub(super) fn keys_for(&self, cmd: Cmd) -> Option<String> {
        let mut bindings = self.keymap.bindings().iter();
        let binding = bindings.find(|binding| binding.action.cmd == cmd)?;
        binding.keys.first().map(|keys| display(keys))
    }

    pub(super) fn restart_key(&self) -> String {
        if self.takes_all_keys() {
            return RESTART_ANYWHERE.into();
        }
        self.keys_for(Cmd::Rerun)
            .unwrap_or_else(|| RESTART_KEY.to_string())
    }

    pub(super) fn on_typed(&mut self, typed: Typed) -> Vec<Effect> {
        let prompt = match typed {
            Typed::Changed => {
                self.apply_filter();
                return Vec::new();
            }
            Typed::Submitted => self.prompt.take(),
            Typed::Cancelled => {
                let filtered = self.prompt.take().is_some_and(|p| p.kind == Kind::Filter);
                if filtered {
                    self.set_filter("");
                }
                None
            }
        };
        if let Some(prompt) = &prompt {
            self.remember(prompt);
        }
        match prompt {
            Some(prompt) if prompt.kind == Kind::Command => {
                let is_shutdown = command::parse(prompt.text()) == Ok(Cmd::Shutdown);
                if is_shutdown && prompt.is_clicked {
                    return self.shut_down(true);
                }
                self.run_typed(prompt.text())
            }
            Some(prompt) => {
                self.set_filter(prompt.text());
                if let Some(pane) = self.panes.open_mut() {
                    pane.keep_search();
                }
                Vec::new()
            }
            None => Vec::new(),
        }
    }

    /// For the arrow keys of the next prompts.
    fn remember(&mut self, prompt: &Prompt) {
        let typed = match prompt.kind {
            Kind::Command => &mut self.typed_commands,
            Kind::Filter => &mut self.typed_filters,
        };
        let text = prompt.text();
        if !text.trim().is_empty() && typed.last().is_none_or(|last| last != text) {
            typed.push(text.into());
        }
    }

    fn apply_filter(&mut self) {
        let filter = self.prompt.as_ref().filter(|p| p.kind == Kind::Filter);
        if let Some(text) = filter.map(|prompt| prompt.text().to_string()) {
            self.set_filter(&text);
        }
    }

    fn set_filter(&mut self, text: &str) {
        if let Some(pane) = self.panes.open_mut() {
            return pane.set_search(text);
        }
        match (&mut self.detail, &self.snapshot) {
            (Some(detail), Some(snapshot)) => detail.set_search(text, snapshot),
            _ => {
                if let Some(page) = self.pages.get_mut(self.open) {
                    page.screen.set_filter(text);
                }
            }
        }
    }
}

pub(super) fn is_plain(event: KeyEvent, c: char) -> bool {
    event.code == KeyCode::Char(c) && event.modifiers == KeyModifiers::NONE
}

fn is_ctrl_c(event: KeyEvent) -> bool {
    event.code == KeyCode::Char('c') && event.modifiers == KeyModifiers::CONTROL
}
