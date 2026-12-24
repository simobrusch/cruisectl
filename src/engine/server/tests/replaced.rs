//! A text of somebody else that a change replaced, all the way from the engine to
//! the screen.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use jiff::{SignedDuration, Timestamp};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use serde_json::json;

use super::*;
use crate::domain::{EditStage, StoryRequest, TITLE};
use crate::engine::Desk;
use crate::jira::JiraCloud;
use crate::jira::fake::data::Data;
use crate::jira::fake::{Fake, cloud};
use crate::paths::{Folders, Paths, Profile};
use crate::story_draft::DraftStore;
use crate::ui::app::{App, Effect};
use crate::ui::keymap::KeyMap;

const THEIRS: &str = "What Lena wrote";

struct Office {
    folder: TempDir,
    jira: Fake,
    client: Arc<JiraCloud>,
}

impl Office {
    fn new() -> Self {
        let (jira, client) = cloud(Data::scrum());
        Self {
            folder: TempDir::new().expect("temp dir"),
            jira,
            client: Arc::new(client),
        }
    }

    /// A new engine with the files of the one before.
    async fn engine(&self) -> Server {
        let folder = |name: &str| self.folder.path().join(name);
        let ports = Ports {
            jira: self.client.clone(),
            ..demo::ports(Timestamp::UNIX_EPOCH)
        };
        let store = Store::open(&folder("test.db")).expect("store");
        let engine = Engine::new(ports, store, true);
        engine.sync().await;
        let folders = Folders {
            config: folder("config"),
            data: folder("data"),
            runtime: None,
            temp: folder("temp"),
        };
        let paths = Paths::in_folders(&folders, 501, &Profile::demo());
        let desk = Desk::new(DraftStore::new(&paths), None);
        engine.keep_drafts(desk).await;
        Server::new(engine)
    }
}

struct Window {
    app: App,
    client: DuplexStream,
    /// One second later with each key.
    now: Timestamp,
}

impl Window {
    async fn open(server: &Server) -> Self {
        let mut window = Self {
            app: App::new(KeyMap::default()),
            client: connected(server).await,
            now: Timestamp::UNIX_EPOCH,
        };
        window.hear_a_snapshot().await;
        window
    }

    async fn hear_a_snapshot(&mut self) {
        self.hear_until(|message| matches!(message, ToUi::Snapshot(_)))
            .await;
    }

    async fn hear_until(&mut self, is_it: impl Fn(&ToUi) -> bool) {
        loop {
            let message = read(&mut self.client).await.expect("should stay connected");
            let is_last = is_it(&message);
            self.app.on_message(message);
            if is_last {
                return;
            }
        }
    }

    async fn hear_an_answer(&mut self) {
        self.hear_until(|message| matches!(message, ToUi::NewStory { .. }))
            .await;
    }

    fn text(&self) -> String {
        let mut terminal = Terminal::new(TestBackend::new(160, 45)).expect("terminal");
        let draw = |frame: &mut ratatui::Frame| self.app.draw(frame, self.now);
        terminal.draw(draw).expect("draws");
        terminal.backend().to_string()
    }

    /// Looks at the screen, presses a key and tells the engine.
    async fn press(&mut self, event: KeyEvent) -> Vec<StoryRequest> {
        self.text();
        self.now += SignedDuration::from_secs(1);
        let effects = self.app.on_key(event, self.now);
        self.tell(effects).await
    }

    async fn key(&mut self, key: char) -> Vec<StoryRequest> {
        self.press(KeyCode::Char(key).into()).await
    }

    /// Edits the first story of the board.
    async fn edit(&mut self) -> Vec<StoryRequest> {
        for key in ":board".chars() {
            self.key(key).await;
        }
        self.press(KeyCode::Enter.into()).await;
        self.key('e').await
    }

    async fn tick(&mut self) -> Vec<StoryRequest> {
        let effects = self.app.on_tick(self.now);
        self.tell(effects).await
    }

    async fn tell(&mut self, effects: Vec<Effect>) -> Vec<StoryRequest> {
        let mut requests = Vec::new();
        for effect in effects {
            if let Effect::Send(message) = effect {
                if let ToEngine::NewStory { request, .. } = &message {
                    requests.push((**request).clone());
                }
                send(&mut self.client, message).await;
            }
        }
        requests
    }
}

async fn connected(server: &Server) -> DuplexStream {
    let (mut ours, theirs) = duplex(1 << 20);
    let one = server.clone();
    server.connections.spawn(async move {
        let (reader, writer) = tokio::io::split(theirs);
        one.serve(reader, writer).await
    });
    send(&mut ours, ToEngine::Hello { protocol: PROTOCOL }).await;
    ours
}

fn edit() -> StoryRequest {
    StoryRequest::Edit {
        key: StoryKey("PAY-1".into()),
    }
}

fn is_shown(request: &StoryRequest) -> bool {
    matches!(request, StoryRequest::Shown { .. })
}

/// The engine stops during a save, so its answer and its end come close together.
#[tokio::test(start_paused = true)]
async fn a_replaced_text_that_nobody_saw_comes_again_until_somebody_has() {
    let office = Office::new();
    let server = office.engine().await;
    let mut window = Window::open(&server).await;
    assert_eq!(window.edit().await, [edit()]);
    window.hear_an_answer().await;
    window.key('!').await;
    let save = KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL);
    office.jira.edit(|data| {
        data.writes.just_before = Some(|data| data.lena_writes(1, TITLE, json!(THEIRS)));
    });
    window.press(save).await;
    let mut updates = server.engine.subscribe();
    let is_saving = |s: &Arc<Snapshot>| s.edits.iter().any(|x| x.stage == EditStage::Saving);
    let saving = timeout(LIMIT, updates.wait_for(is_saving)).await;
    drop(saving.expect("saves").expect("open"));
    drop(updates);
    server.close().await;
    // The window handles all that waits before it draws.
    window
        .hear_until(|message| matches!(message, ToUi::Bye))
        .await;

    let server = office.engine().await;
    window.client = connected(&server).await;
    window.hear_a_snapshot().await;
    assert!(!window.text().contains(THEIRS), "{}", window.text());
    assert_eq!(window.tick().await.into_iter().find(is_shown), None);

    let mut next = Window::open(&server).await;
    next.edit().await;
    next.hear_an_answer().await;
    assert!(next.text().contains(THEIRS), "{}", next.text());
    let requests = next.key('y').await;
    assert!(
        matches!(&requests[..], [shown, next] if is_shown(shown) && *next == edit()),
        "{requests:?}"
    );
    // The answer to the first one, and then the story without that text.
    next.hear_an_answer().await;
    next.hear_an_answer().await;
    assert!(!next.text().contains(THEIRS), "{}", next.text());
    assert_eq!(server.engine.subscribe().borrow().edits, []);
}

/// The window only sends what the engine has offered.
#[tokio::test(start_paused = true)]
async fn the_key_for_undo_takes_a_saved_change_back() {
    let office = Office::new();
    let server = office.engine().await;
    let mut window = Window::open(&server).await;
    let title = || {
        let snapshot = server.engine.subscribe().borrow().clone();
        let mut stories = snapshot.stories.iter();
        let story = stories.find(|story| story.key.0 == "PAY-1");
        story.expect("a story").title.clone()
    };
    let old = title();
    window.edit().await;
    window.hear_an_answer().await;
    window.key('!').await;
    let save = KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL);
    window.press(save).await;
    window.hear_an_answer().await;
    assert_ne!(title(), old);

    window.key('u').await;
    window
        .hear_until(|message| matches!(message, ToUi::Outcome { .. }))
        .await;
    assert_eq!(title(), old);
}
