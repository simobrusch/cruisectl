//! Keys that send a signal to the program in a session.

use std::fs;

use cruisectl::protocol::{Input, ToEngine, ToUi};
use cruisectl::terminal::{Held, Key, KeyName, Row, Size, View};
use cruisectl::ui::client::Client;
use tokio::time::timeout;
use uuid::Uuid;

use super::world::*;

const SIZE: Size = Size {
    columns: 80,
    rows: 24,
};

/// A shell in a session of the real engine.
struct Shell {
    client: Client,
    session: Uuid,
    shown: View,
}

impl Shell {
    async fn start(world: &World) -> Self {
        let mut client = world.connect().await;
        let start = ToEngine::StartShell {
            ask: 1,
            folder: world.paths.data_dir.clone(),
            size: SIZE,
        };
        client.send(start).expect("should send");
        let started = |message| match message {
            ToUi::Started { session, .. } => Some(session.expect("should start")),
            _ => None,
        };
        let session = find(&mut client, started).await;
        let open = ToEngine::Open {
            session,
            size: SIZE,
        };
        client.send(open).expect("should send");
        Self {
            client,
            session,
            shown: View::default(),
        }
    }

    fn press(&self, key: Key) {
        let input = ToEngine::Input {
            session: self.session,
            input: Input::Key(key),
        };
        self.client.send(input).expect("should send");
    }

    fn enter(&self, line: &str) {
        for key in line.chars().map(KeyName::Character) {
            self.press(Key::new(key));
        }
        self.press(Key::new(KeyName::Enter));
    }

    async fn until(&mut self, text: &str) {
        let showing = async {
            while !self.text().contains(text) {
                let message = self.client.next().await;
                if let ToUi::View { whole, changes, .. } = message.expect("should go on") {
                    if whole {
                        self.shown = View::default();
                    }
                    changes.apply(&mut self.shown);
                }
            }
        };
        let result = timeout(PATIENCE, showing).await;
        assert!(result.is_ok(), "{text:?} is missing in\n{}", self.text());
    }

    fn text(&self) -> String {
        let rows: Vec<String> = self.shown.rows.iter().map(Row::text).collect();
        rows.join("\n")
    }
}

/// Some tools start their programs with signals switched off, and a program
/// hands that on to all that it starts.
#[tokio::test]
async fn control_keys_work_although_the_engine_was_started_with_ignored_signals() {
    let world = World::demo();
    world.switch_on("ignores-signals");
    let mut shell = Shell::start(&world).await;
    shell.until("Ignored: 0").await;
    // Ctrl+\ leaves no file behind.
    shell.enter("ulimit -c 0");

    for (number, key) in [(1, 'c'), (2, '\\'), (3, 'z')] {
        let file = world.paths.data_dir.join(format!("file{number}"));
        fs::write(file, format!("runs {number}\n")).expect("write");
        // Shows the file and stays.
        shell.enter(&format!("tail -f file{number}"));
        shell.until(&format!("runs {number}")).await;
        shell.press(Key {
            held: Held::CTRL,
            ..Key::new(KeyName::Character(key))
        });
        // The text on the screen is not the one that was typed.
        shell.enter(&format!("echo back $((10 + {number}))"));
        shell.until(&format!("back 1{number}")).await;
    }

    shell.client.send(ToEngine::Shutdown).expect("should send");
    assert!(says_bye(&mut shell.client).await);
    world.until_ended().await;
}
