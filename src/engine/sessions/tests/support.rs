//! What the tests share: a folder, sessions in it, and a client.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use tempfile::TempDir;
use tokio::sync::watch;
use tokio::time::timeout;
use uuid::Uuid;

use crate::domain::SessionState;
use crate::engine::sessions::begin::Start;
use crate::engine::sessions::status::Patience;
use crate::engine::sessions::terminals::HISTORY;
use crate::engine::sessions::{Client, Desk, Terminals, Told};
use crate::protocol::{Input, Signal, ToUi};
use crate::pty::{self, Launch, Limits};
use crate::terminal::{Colors, Key, KeyName, Row, Size, View};

/// Far more than anything here takes.
pub const PATIENCE: Duration = Duration::from_secs(60);
pub const SIZE: Size = Size {
    columns: 80,
    rows: 24,
};

/// A script for `sh` in this folder, with the rights of the user.
pub fn launch(script: &str, folder: &Path) -> Launch {
    Launch {
        program: "/bin/sh".into(),
        args: vec!["-c".into(), script.into()],
        folder: folder.canonicalize().expect("a folder"),
        env: vec![("PATH".into(), "/usr/bin:/bin".into())],
        size: pty::Size {
            rows: 1,
            columns: 1,
        },
        limits: Limits::CleanUpOnly {
            in_work_folder: false,
        },
    }
}

pub struct World {
    pub terminals: Terminals,
    pub folder: TempDir,
}

/// The state is in `news`.
pub struct Session {
    pub id: Uuid,
    pub news: watch::Receiver<Told>,
}

impl World {
    pub fn new() -> Self {
        Self::with_patience(Patience::default())
    }

    pub fn with_patience(patience: Patience) -> Self {
        Self {
            terminals: Terminals::with(patience, HISTORY),
            folder: tempfile::tempdir().expect("temp dir"),
        }
    }

    /// So many bytes for the lines above the screens.
    pub fn with_history(history: usize) -> Self {
        Self {
            terminals: Terminals::with(Patience::default(), history),
            ..Self::new()
        }
    }

    pub async fn try_start(&self, script: &str) -> Result<Session, String> {
        let id = Uuid::new_v4();
        let start = Start {
            id,
            is_agent: true,
            launch: launch(script, self.folder.path()),
            size: SIZE,
            colors: Colors::default(),
        };
        let news = self.terminals.start(start).await?;
        Ok(Session { id, news })
    }

    pub async fn start(&self, script: &str) -> Session {
        self.try_start(script).await.expect("should start")
    }

    /// A client that has the session open.
    pub fn look_at(&self, session: &Session, size: Size) -> Looker {
        let looker = Looker::new(self, session.id);
        let opened = self.terminals.open(session.id, looker.client.clone(), size);
        opened.expect("should open");
        looker
    }
}

impl Session {
    /// Waits for a state that fits.
    pub async fn until(&mut self, fits: impl Fn(&SessionState) -> bool) -> Told {
        let waiting = self.news.wait_for(|told| fits(&told.state));
        let told = timeout(PATIENCE, waiting)
            .await
            .map(|told| told.map(|x| x.clone()));
        let Ok(told) = told else {
            panic!("it stays {:?}", self.news.borrow().state);
        };
        told.expect("should go on")
    }

    pub async fn end(&mut self) -> Told {
        self.until(SessionState::is_over).await
    }
}

/// Shows a session as a UI does.
pub struct Looker {
    pub terminals: Terminals,
    pub client: Client,
    pub session: Uuid,
    pub shown: View,
}

impl Looker {
    pub fn new(world: &World, session: Uuid) -> Self {
        Self::of(world.terminals.clone(), session)
    }

    pub fn of(terminals: Terminals, session: Uuid) -> Self {
        let client = Client {
            id: Uuid::new_v4(),
            desk: Desk::default(),
            colors: Arc::default(),
        };
        Self {
            terminals,
            client,
            session,
            shown: View::default(),
        }
    }

    pub async fn next(&mut self) -> ToUi {
        let message = timeout(PATIENCE, self.client.desk.next()).await;
        let message = message.expect("a message");
        if let ToUi::View { whole, changes, .. } = &message {
            if *whole {
                self.shown = View::default();
            }
            (**changes).clone().apply(&mut self.shown);
        }
        message
    }

    /// Reads on until a message fits.
    pub async fn find<T>(&mut self, fits: impl Fn(ToUi) -> Option<T>) -> T {
        loop {
            if let Some(found) = fits(self.next().await) {
                return found;
            }
        }
    }

    pub fn text(&self) -> String {
        let rows = self.shown.rows.iter().map(Row::text);
        rows.collect::<Vec<_>>().join("\n")
    }

    /// Reads on until this is on the screen.
    pub async fn until(&mut self, text: &str) {
        let showing = async {
            while !self.text().contains(text) {
                self.next().await;
            }
        };
        let result = timeout(PATIENCE, showing).await;
        assert!(result.is_ok(), "{text:?} is missing in\n{}", self.text());
    }

    pub async fn send(&self, input: Input) -> Result<(), &'static str> {
        self.terminals
            .input(self.session, &self.client, input)
            .await
    }

    pub async fn press(&self, name: KeyName) {
        let sent = self.send(Input::Key(Key::new(name))).await;
        sent.expect("should send");
    }

    /// Types a line and Enter.
    pub async fn enter(&self, line: &str) {
        for key in line.chars() {
            self.press(KeyName::Character(key)).await;
        }
        self.press(KeyName::Enter).await;
    }

    pub async fn refusal(&mut self) -> String {
        self.find(|message| match message {
            ToUi::Refused { why, .. } => Some(why),
            _ => None,
        })
        .await
    }

    pub async fn signal(&mut self) -> Signal {
        self.find(|message| match message {
            ToUi::Signal { signal, .. } => Some(signal),
            _ => None,
        })
        .await
    }

    pub async fn until_ended(&mut self) {
        let is_end = |message| matches!(message, ToUi::SessionEnded { .. }).then_some(());
        self.find(is_end).await;
    }
}
