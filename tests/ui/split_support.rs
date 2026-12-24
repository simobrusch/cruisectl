//! Several shells in panes, and an engine that is only made up.

use std::collections::BTreeMap;
use std::path::PathBuf;

use crossterm::event::{KeyCode, MouseButton, MouseEventKind};
use cruisectl::domain::*;
use cruisectl::protocol::{Input, ToEngine, ToUi};
use cruisectl::terminal::{KeyName, Screen, Size, View};
use cruisectl::ui::app::Effect;
use uuid::Uuid;

use super::detail_support::with;
use super::support::*;

pub const SMALL: (u16, u16) = (80, 24);
pub const LARGE: (u16, u16) = (160, 45);
pub const DRAG: MouseEventKind = MouseEventKind::Drag(MouseButton::Left);
pub const UP: MouseEventKind = MouseEventKind::Up(MouseButton::Left);

/// The folders of the shells. No name is a part of another one.
const NAMES: [&str; 6] = ["alpha", "bravo", "coral", "delta", "eagle", "flint"];

pub fn id(name: &str) -> Uuid {
    let index = NAMES.iter().position(|known| *known == name);
    Uuid::from_u128(index.expect("a shell") as u128 + 1)
}

pub fn shell(name: &str) -> Shell {
    Shell {
        id: id(name),
        folder: PathBuf::from(format!("/work/{name}")),
        state: SessionState::Running { quiet_since: None },
        since: now(),
        notes: Vec::new(),
    }
}

/// With so many shells, and the sessions of the demo.
pub fn with_shells(count: usize) -> Snapshot {
    with(|s| s.shells = NAMES[..count].iter().map(|name| shell(name)).collect())
}

struct Program {
    screen: Screen,
    size: Size,
    is_open: bool,
}

/// The app with an engine that answers.
pub struct Split {
    pub ui: Ui,
    programs: BTreeMap<Uuid, Program>,
    /// What the app told the engine since the last look.
    told: Vec<ToEngine>,
    /// Other effects.
    pub others: Vec<Effect>,
    /// Whether questions about older lines wait for [`Self::answer_late`].
    pub answers_late: bool,
    waiting: Vec<(Uuid, u64, usize)>,
}

impl Split {
    /// The screen of the agents, with all the shells in the list.
    pub fn new(size: (u16, u16)) -> Self {
        let mut ui = Ui::showing(with_shells(NAMES.len()));
        ui.size = size;
        Self::of(ui)
    }

    pub fn of(mut ui: Ui) -> Self {
        ui.command(":agents");
        let mut split = Self {
            ui,
            programs: BTreeMap::new(),
            told: Vec::new(),
            others: Vec::new(),
            answers_late: false,
            waiting: Vec::new(),
        };
        split.tick();
        split
    }

    /// One shell beside the other, the last one with the focus.
    pub fn columns(size: (u16, u16), names: &[&str]) -> Self {
        let mut split = Self::new(size);
        for (index, name) in names.iter().enumerate() {
            if index > 0 {
                split.window("v");
                split.window("L");
            }
            split.open(name);
        }
        split
    }

    /// Draws, and lets the engine answer.
    pub fn tick(&mut self) {
        for _ in 0..3 {
            self.ui.buffer();
            let effects = self.ui.app.on_tick(now());
            self.take(effects);
        }
    }

    pub fn take(&mut self, effects: Vec<Effect>) {
        for effect in effects {
            let Effect::Send(message) = effect else {
                self.others.push(effect);
                continue;
            };
            self.answer(&message);
            self.told.push(message);
        }
    }

    fn answer(&mut self, message: &ToEngine) {
        let (session, size) = match message {
            ToEngine::Open { session, size } | ToEngine::Resize { session, size } => {
                (*session, *size)
            }
            ToEngine::Close { session } => {
                if let Some(program) = self.programs.get_mut(session) {
                    program.is_open = false;
                }
                return;
            }
            ToEngine::History {
                session,
                before,
                count,
            } => {
                self.waiting.push((*session, *before, *count));
                if !self.answers_late {
                    self.answer_late();
                }
                return;
            }
            _ => return,
        };
        let program = self.programs.entry(session).or_insert_with(|| Program {
            screen: Screen::new(size, 1_000),
            size,
            is_open: true,
        });
        program.is_open = true;
        program.size = size;
        program.screen.resize(size);
        self.show(session);
    }

    /// Sends the older lines that the app has asked for.
    pub fn answer_late(&mut self) {
        for (session, before, count) in std::mem::take(&mut self.waiting) {
            let program = self.programs.get_mut(&session).expect("an open program");
            let page = program.screen.history(before, count);
            self.ui.app.on_message(ToUi::History {
                session,
                before,
                page,
            });
        }
    }

    /// Another window shows this shell as well, and has been used last.
    pub fn resize_elsewhere(&mut self, name: &str, (columns, rows): (u16, u16)) {
        let program = self.programs.get_mut(&id(name)).expect("an open program");
        program.screen.resize(Size { columns, rows });
        self.show(id(name));
    }

    fn show(&mut self, session: Uuid) {
        let program = self.programs.get_mut(&session).expect("an open program");
        if program.is_open {
            let changes = program.screen.view().changes_since(&View::default());
            self.ui.app.on_message(ToUi::View {
                session,
                whole: true,
                changes: Box::new(changes),
            });
        }
    }

    /// The program of this shell writes something.
    pub fn write(&mut self, name: &str, output: &str) {
        let program = self.programs.get_mut(&id(name)).expect("an open program");
        let output = output.replace('\n', "\r\n");
        program.screen.feed(output.as_bytes());
        self.show(id(name));
    }

    /// The size that the program has.
    pub fn size_of(&self, name: &str) -> (u16, u16) {
        let size = self.programs[&id(name)].size;
        (size.columns, size.rows)
    }

    pub fn is_open(&self, name: &str) -> bool {
        self.programs.get(&id(name)).is_some_and(|x| x.is_open)
    }

    pub fn keys(&mut self, text: &str) {
        for key in text.chars() {
            self.key(KeyCode::Char(key));
        }
    }

    pub fn key(&mut self, code: KeyCode) {
        let effects = self.ui.key(code);
        self.take(effects);
        self.tick();
    }

    pub fn ctrl(&mut self, key: char) {
        let effects = self.ui.ctrl(key);
        self.take(effects);
        self.tick();
    }

    /// `Ctrl+w` before each of these keys.
    pub fn window(&mut self, keys: &str) {
        for key in keys.chars() {
            self.ctrl('w');
            self.key(KeyCode::Char(key));
        }
    }

    /// Opens a shell from the list in this pane.
    pub fn open(&mut self, name: &str) {
        self.keys("/");
        self.keys(name);
        self.key(ENTER);
        self.key(ENTER);
        assert!(self.is_open(name), "{}", self.ui.text());
    }

    pub fn mouse(&mut self, kind: MouseEventKind, place: (u16, u16)) {
        let effects = self.ui.mouse(kind, place);
        self.take(effects);
        self.tick();
    }

    /// Presses the button here, and lets it go there.
    pub fn drag(&mut self, from: (u16, u16), to: (u16, u16)) {
        self.mouse(LEFT, from);
        self.mouse(DRAG, to);
        self.mouse(UP, to);
    }

    /// Where the title with this name is.
    pub fn title(&self, name: &str) -> (u16, u16) {
        let places = self.titles_of(name);
        *places
            .first()
            .unwrap_or_else(|| panic!("no pane with {name}"))
    }

    /// Not the names of the tabs.
    fn titles_of(&self, name: &str) -> Vec<(u16, u16)> {
        let places = self.ui.places_of(&format!("─ shell in {name}")).into_iter();
        places.map(|(x, y)| (x + 2, y)).collect()
    }

    /// The titles from the top left, as far as they name a shell.
    pub fn titles(&self) -> Vec<&'static str> {
        let mut all: Vec<_> = NAMES
            .iter()
            .flat_map(|name| {
                let places = self.titles_of(name);
                places.into_iter().map(move |(x, y)| ((y, x), *name))
            })
            .collect();
        all.sort_unstable();
        all.into_iter().map(|(_, name)| name).collect()
    }

    /// What the app told the engine since the last time.
    pub fn told(&mut self) -> Vec<ToEngine> {
        std::mem::take(&mut self.told)
    }

    /// The characters that reached each shell since the last time.
    pub fn typed(&mut self) -> BTreeMap<&'static str, String> {
        let mut typed: BTreeMap<_, String> = BTreeMap::new();
        for message in self.told() {
            let ToEngine::Input {
                session,
                input: Input::Key(key),
            } = message
            else {
                continue;
            };
            let name = NAMES.iter().find(|name| id(name) == session);
            let text = typed.entry(*name.expect("a shell")).or_default();
            if key.held.has(cruisectl::terminal::Held::CTRL) {
                text.push('^');
            }
            match key.name {
                KeyName::Character(c) => text.push(c),
                other => *text = format!("{text}<{other:?}>"),
            }
        }
        typed
    }
}

pub fn text_of(typed: &[(&'static str, &str)]) -> BTreeMap<&'static str, String> {
    typed
        .iter()
        .map(|(name, text)| (*name, (*text).to_string()))
        .collect()
}
