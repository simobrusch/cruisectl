//! Where a key press goes: the prompt, a question, the help or the screen.

use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

use super::{App, Effect, Engine, Note, Unseen};
use crate::domain::Action;
use crate::protocol::ToEngine;
use crate::ui::command::{self, Cmd, ScreenId};
use crate::ui::key::{Key, display};
use crate::ui::keymap::Press;
use crate::ui::screens::detail::Detail;
use crate::ui::screens::help::Help;
use crate::ui::screens::prompt::{Kind, Prompt, Typed};

/// Restarts a stopped engine if the action "Run again" has no key.
const RESTART_KEY: char = 'r';

impl App {
    pub fn on_key(&mut self, event: KeyEvent) -> Vec<Effect> {
        if event.kind == KeyEventKind::Release {
            return Vec::new();
        }
        self.note = None;
        if self.too_small.get() {
            self.pending.clear();
            return self.on_unseen_key(event);
        }
        self.unseen = Unseen::default();
        self.messages.drop_seen();
        if self.is_free_ctrl_c(event) {
            self.pending.clear();
            self.note = Some(Note::HowToQuit);
            return Vec::new();
        }
        if let Some(prompt) = &mut self.prompt {
            let typed = prompt.on_key(event);
            return self.on_typed(typed);
        }
        if !self.questions.is_empty() {
            self.pending.clear();
            return self.on_answer(event);
        }
        self.on_bound_key(event)
    }

    fn on_bound_key(&mut self, event: KeyEvent) -> Vec<Effect> {
        let restarts = self.can_restart() && self.is_restart_key(event);
        // The message line promises this key, whatever else it may mean.
        if restarts && self.keys_for(Cmd::Rerun).is_none() {
            return self.on_restart_key();
        }
        let pending = std::mem::take(&mut self.pending);
        match self.press(&pending, event) {
            Press::Run(cmd) => self.run(cmd),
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
            return vec![Effect::Quit];
        }
        Vec::new()
    }

    /// Whether this is Ctrl+C where the user gave it no meaning. In the prompt
    /// and in questions no key has a meaning of its own.
    fn is_free_ctrl_c(&self, event: KeyEvent) -> bool {
        let bound = self.prompt.is_none()
            && self.questions.is_empty()
            && [self.pending.as_slice(), &[]]
                .iter()
                .any(|pending| self.press(pending, event) != Press::Nothing);
        is_ctrl_c(event) && !bound
    }

    fn is_restart_key(&self, event: KeyEvent) -> bool {
        match self.keys_for(Cmd::Rerun) {
            Some(_) => self.press(&[], event) == Press::Run(Cmd::Rerun),
            None => is_plain(event, RESTART_KEY),
        }
    }

    fn press(&self, pending: &[Key], event: KeyEvent) -> Press {
        Key::from_event(event).map_or(Press::Nothing, |key| self.keymap.press(pending, key))
    }

    /// Pasted text counts only where text is typed.
    pub fn on_paste(&mut self, text: &str) {
        if self.too_small.get() {
            return;
        }
        if let Some(prompt) = &mut self.prompt {
            prompt.insert(text);
            self.on_typed(Typed::Changed);
        }
    }

    /// The first keys that run the command, as shown to the user.
    pub(super) fn keys_for(&self, cmd: Cmd) -> Option<String> {
        let mut bindings = self.keymap.bindings().iter();
        let binding = bindings.find(|binding| binding.action.cmd == cmd)?;
        binding.keys.first().map(|keys| display(keys))
    }

    /// Fills in the key of an action that a notice names as `{action}`, because
    /// screens do not know the keys of the user.
    fn with_keys(&self, notice: String) -> String {
        let mut bindings = self.keymap.bindings().iter();
        let name = |action: &str| format!("{{{action}}}");
        let Some(binding) = bindings.find(|b| notice.contains(&name(b.action.name))) else {
            return notice;
        };
        let keys = binding.keys.first().map(|keys| display(keys));
        keys.map_or("This key has no use here.".into(), |keys| {
            notice.replace(&name(binding.action.name), &keys)
        })
    }

    pub(super) fn restart_key(&self) -> String {
        self.keys_for(Cmd::Rerun)
            .unwrap_or_else(|| RESTART_KEY.to_string())
    }

    fn on_typed(&mut self, typed: Typed) -> Vec<Effect> {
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
            Some(prompt) if prompt.kind == Kind::Command => self.run_typed(prompt.text()),
            Some(prompt) => {
                self.set_filter(prompt.text());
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
        match (&mut self.detail, &self.snapshot) {
            (Some(detail), Some(snapshot)) => detail.set_search(text, snapshot),
            _ => {
                if let Some(page) = self.pages.get_mut(self.open) {
                    page.screen.set_filter(text);
                }
            }
        }
    }

    fn run_typed(&mut self, text: &str) -> Vec<Effect> {
        if text.trim().is_empty() {
            return Vec::new();
        }
        match command::parse(text) {
            Ok(Cmd::Help) if self.help.is_some() => Vec::new(),
            Ok(cmd) => self.run(cmd),
            Err(problem) => {
                self.messages.fail(&problem);
                Vec::new()
            }
        }
    }

    /// Every key except the answers and those for scrolling is ignored. Nothing
    /// counts before the question was drawn, and a yes only after its end was.
    fn on_answer(&mut self, event: KeyEvent) -> Vec<Effect> {
        let Some(question) = self.questions.front_mut().filter(|q| q.was_drawn()) else {
            return Vec::new();
        };
        let yes = is_plain(event, 'y') && question.was_read();
        let no = is_plain(event, 'n') || event.code == KeyCode::Esc;
        if !(yes || no) {
            match event.code {
                KeyCode::Down => question.scroll_down(),
                KeyCode::Up => question.scroll_up(),
                _ if is_plain(event, 'j') => question.scroll_down(),
                _ if is_plain(event, 'k') => question.scroll_up(),
                _ => {}
            }
            return Vec::new();
        }
        match self.questions.pop_front() {
            Some(question) if yes => self.settle(question.yes),
            Some(question) => {
                if let Some(text) = question.after_no {
                    self.messages.inform(text);
                }
                Vec::new()
            }
            None => Vec::new(),
        }
    }

    fn run(&mut self, cmd: Cmd) -> Vec<Effect> {
        match cmd {
            Cmd::Rerun if self.can_restart() => return self.on_restart_key(),
            Cmd::Rerun if self.engine == Engine::Starting => {}
            Cmd::CommandPrompt => {
                self.prompt = Some(Prompt::new(Kind::Command, &self.typed_commands));
            }
            Cmd::Show(id) => self.show(id),
            Cmd::Sync => {
                self.say_when_it_syncs();
                return self.dispatch(vec![Effect::Send(ToEngine::Sync)]);
            }
            Cmd::Redraw => self.redraws += 1,
            Cmd::Quit => return vec![Effect::Quit],
            Cmd::Shutdown => return self.shut_down(),
            Cmd::NotReady(_) => self.messages.inform(&cmd.notice().unwrap_or_default()),
            Cmd::Help => {
                self.help = match self.help {
                    Some(_) => None,
                    None => Some(Help::new(&self.keymap)),
                }
            }
            Cmd::Back if self.help.is_some() => self.help = None,
            _ => match &mut self.help {
                Some(help) => help.on_cmd(cmd),
                None if cmd == Cmd::Filter => {
                    if let Some(detail) = &mut self.detail {
                        detail.begin_search();
                    }
                    self.prompt = Some(Prompt::new(Kind::Filter, &self.typed_filters));
                }
                None => return self.run_on_screen(cmd),
            },
        }
        Vec::new()
    }

    fn show(&mut self, id: ScreenId) {
        if let Some(index) = self.pages.iter().position(|page| page.id == id) {
            self.open = index;
            self.help = None;
            self.detail = None;
        }
    }

    fn run_on_screen(&mut self, cmd: Cmd) -> Vec<Effect> {
        let (Some(snapshot), Some(page)) = (&self.snapshot, self.pages.get_mut(self.open)) else {
            return Vec::new();
        };
        if self.fell_back.get() {
            return Vec::new();
        }
        if cmd == Cmd::Undo {
            return self.dispatch(vec![Effect::act(Action::Undo)]);
        }
        let (effects, notice) = match &mut self.detail {
            Some(detail) if cmd == Cmd::Back => {
                if !detail.end_search() {
                    self.detail = None;
                }
                return Vec::new();
            }
            Some(detail) => (detail.on_cmd(cmd, snapshot), detail.take_notice()),
            None => {
                let item = page.screen.current(snapshot).filter(|_| cmd == Cmd::Open);
                if let Some(item) = item {
                    match Detail::open(&item, snapshot) {
                        Ok(detail) => self.detail = Some(detail),
                        Err(text) => self.messages.inform(&text),
                    }
                    return Vec::new();
                }
                (page.screen.on_cmd(cmd, snapshot), page.screen.take_notice())
            }
        };
        if let Some(notice) = notice {
            self.messages.inform(&self.with_keys(notice));
        }
        self.dispatch(effects)
    }
}

fn is_plain(event: KeyEvent, c: char) -> bool {
    event.code == KeyCode::Char(c) && event.modifiers == KeyModifiers::NONE
}

fn is_ctrl_c(event: KeyEvent) -> bool {
    event.code == KeyCode::Char('c') && event.modifiers == KeyModifiers::CONTROL
}
