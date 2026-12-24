//! An app with an open terminal, and a program that is only made up.

use std::path::PathBuf;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use cruisectl::domain::*;
use cruisectl::protocol::{Input, Signal, ToEngine, ToUi};
use cruisectl::terminal::{KeyName, Screen, Size, View};
use cruisectl::ui::app::Effect;
use uuid::Uuid;

use super::detail_support::with;
use super::support::*;

pub const ID: Uuid = Uuid::from_u128(1);

/// With one shell, and the sessions of the demo.
pub fn with_shell() -> Snapshot {
    let shell = Shell {
        id: ID,
        folder: PathBuf::from("/work/api"),
        state: SessionState::Running { quiet_since: None },
        since: now(),
        notes: Vec::new(),
    };
    with(|s| s.shells.push(shell))
}

/// The room for a program in a window of this size.
pub fn room((columns, rows): (u16, u16)) -> Size {
    Size {
        columns,
        rows: rows - 5,
    }
}

pub struct Running {
    pub ui: Ui,
    screen: Screen,
}

impl Running {
    /// The user has opened the shell and types.
    pub fn typing(output: &str, size: (u16, u16)) -> Self {
        let mut running = Self::open(output, size);
        running.ui.keys("i");
        running
    }

    /// The shell is open, but the keys are for the app.
    pub fn open(output: &str, size: (u16, u16)) -> Self {
        let mut ui = Ui::showing(with_shell());
        ui.size = size;
        ui.command(":agents");
        // The only shell is the last one that runs.
        ui.keys("/shell");
        ui.key(ENTER);
        assert_eq!(ui.key(ENTER), []);
        ui.buffer();
        let told = ui.app.on_tick(now());
        let open = ToEngine::Open {
            session: ID,
            size: room(size),
        };
        assert_eq!(told, [Effect::Send(open)]);
        let screen = Screen::new(room(size), 5_000);
        let mut running = Self { ui, screen };
        running.write(output);
        running
    }

    /// The program writes this.
    pub fn write(&mut self, output: &str) {
        self.screen.feed(output.replace('\n', "\r\n").as_bytes());
        let changes = Box::new(self.screen.view().changes_since(&View::default()));
        self.say(ToUi::View {
            session: ID,
            whole: true,
            changes,
        });
    }

    pub fn say(&mut self, message: ToUi) {
        self.ui.app.on_message(message);
    }

    pub fn signal(&mut self, signal: Signal) {
        self.say(ToUi::Signal {
            session: ID,
            signal,
        });
    }

    /// Lets the engine answer questions about older lines.
    pub fn load(&mut self) {
        loop {
            let told = self.ui.app.on_tick(now());
            let asked = told.into_iter().find_map(|effect| match effect {
                Effect::Send(ToEngine::History { before, count, .. }) => Some((before, count)),
                _ => None,
            });
            let Some((before, count)) = asked else {
                return;
            };
            let page = self.screen.history(before, count);
            self.say(ToUi::History {
                session: ID,
                before,
                page,
            });
        }
    }

    pub fn leave(&mut self) {
        assert_eq!(self.ui.ctrl('q'), []);
    }
}

/// The keys that reached the program: characters as they are, Ctrl as `^`.
pub fn typed(effects: &[Effect]) -> String {
    let one = |effect: &Effect| match effect {
        Effect::Send(ToEngine::Input {
            session: ID,
            input: Input::Key(key),
        }) => {
            let ctrl = key.held.has(cruisectl::terminal::Held::CTRL);
            let name = match key.name {
                KeyName::Character(c) => c.to_string(),
                other => format!("<{other:?}>"),
            };
            format!("{}{name}", if ctrl { "^" } else { "" })
        }
        other => format!("[{other:?}]"),
    };
    effects.iter().map(one).collect()
}

pub fn ctrl(key: char) -> KeyEvent {
    KeyEvent::new(KeyCode::Char(key), KeyModifiers::CONTROL)
}
