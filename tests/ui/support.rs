//! A shell with made-up data, and a screen that shows what reaches it.

use std::future::Future;
use std::time::Duration;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use jiff::{SignedDuration, Timestamp};
use cruisectl::demo;
use cruisectl::domain::{Action, Snapshot, Status, StatusId, StoryKey};
use cruisectl::ports::Ask;
use cruisectl::protocol::{ActionOutcome, PROTOCOL, ToEngine, ToUi};
use cruisectl::ui::app::{App, Effect};
use cruisectl::ui::keymap::KeyMap;
use cruisectl::ui::screens::{Page, Screen, View};
use cruisectl::ui::{Cmd, ScreenId};
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::{Frame, Terminal};

pub const ESC: KeyCode = KeyCode::Esc;
pub const ENTER: KeyCode = KeyCode::Enter;
pub const TAB: KeyCode = KeyCode::Tab;
pub const BACKSPACE: KeyCode = KeyCode::Backspace;

pub fn now() -> Timestamp {
    "2026-03-10T12:00:00Z".parse().expect("valid timestamp")
}

pub fn wait<T>(future: impl Future<Output = T>) -> T {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("runtime")
        .block_on(future)
}

/// The demo sprint, synced 20 seconds ago.
pub fn snapshot() -> Snapshot {
    let ports = demo::ports(now());
    let jira = wait(ports.jira.fetch(&Ask::everything())).expect("demo Jira answers");
    let jira = jira.data.expect("data");
    let github = wait(ports.github.fetch()).expect("demo GitHub answers");
    Snapshot {
        revision: 1,
        demo: true,
        account: None,
        me: jira.me,
        board: jira.board,
        sprints: jira.sprints,
        columns: jira.columns,
        stories: jira.stories,
        denied: jira.denied,
        prs: github.prs,
        runs: github.runs,
        sessions: wait(ports.agents.sessions()).expect("demo agents answer"),
        pending: Vec::new(),
        log: Vec::new(),
        synced_at: Some(now() - SignedDuration::from_secs(20)),
        problems: Vec::new(),
        pauses: Vec::new(),
    }
}

/// The same data, but not made up as far as the UI knows.
pub fn real_snapshot() -> Snapshot {
    Snapshot {
        demo: false,
        ..snapshot()
    }
}

/// Without agents, so that nothing asks before stopping the engine.
pub fn quiet_snapshot() -> Snapshot {
    Snapshot {
        sessions: Vec::new(),
        ..real_snapshot()
    }
}

pub fn welcome(protocol: u32, version: &str, busy: usize) -> ToUi {
    ToUi::Welcome {
        protocol,
        version: version.into(),
        busy,
    }
}

pub fn same_version() -> ToUi {
    welcome(PROTOCOL, env!("CARGO_PKG_VERSION"), 0)
}

pub fn outcome(id: u64, outcome: ActionOutcome) -> ToUi {
    ToUi::Outcome { id, outcome }
}

pub fn failed(id: u64, text: &str) -> ToUi {
    outcome(id, ActionOutcome::Failed(text.into()))
}

pub fn move_story(name: &str) -> Action {
    Action::move_story(StoryKey(name.into()), status("Done").id)
}

/// A status as the demo has it.
pub fn status(name: &str) -> Status {
    Status {
        id: StatusId(name.to_lowercase().replace(' ', "-")),
        name: name.into(),
    }
}

pub fn act(id: u64, action: Action, confirmed: bool) -> Effect {
    Effect::Send(ToEngine::Act {
        id,
        action,
        confirmed,
    })
}

pub fn asks(id: u64) -> ToUi {
    let text = format!("Question {id}?");
    outcome(id, ActionOutcome::NeedsConfirmation(text))
}

/// A probe that has sent two actions, with the IDs 1 and 2.
pub fn two_on_their_way() -> Ui {
    let mut ui = Ui::probes();
    assert_eq!(
        ui.keys("Lu"),
        [
            act(1, move_story("PAY-129"), false),
            act(2, Action::undo(), false)
        ]
    );
    ui
}

pub struct Ui {
    pub app: App,
    pub size: (u16, u16),
}

impl Ui {
    pub fn with(app: App) -> Self {
        Self {
            app,
            size: (80, 24),
        }
    }

    /// The real screens, before any message from the engine.
    pub fn fresh() -> Self {
        Self::with(App::new(KeyMap::default()))
    }

    /// The real screens of a demo, before any message from the engine.
    pub fn fresh_demo() -> Self {
        Self::with(App::new(KeyMap::default()).for_demo(true))
    }

    /// The real screens of a demo with its data.
    pub fn demo() -> Self {
        Self::fresh_demo().receiving(snapshot())
    }

    pub fn real() -> Self {
        Self::showing(real_snapshot())
    }

    pub fn showing(snapshot: Snapshot) -> Self {
        Self::fresh().receiving(snapshot)
    }

    /// Two probe screens, "My work" and "Board", with demo data.
    pub fn probes() -> Self {
        let app = App::with_screens(KeyMap::default(), probe_pages());
        Self::with(app).receiving(snapshot())
    }

    fn receiving(mut self, snapshot: Snapshot) -> Self {
        self.app.on_message(same_version());
        self.app.on_message(ToUi::Snapshot(Box::new(snapshot)));
        self
    }

    /// Presses a key after looking at the screen, as a person does.
    pub fn key(&mut self, code: KeyCode) -> Vec<Effect> {
        self.buffer();
        self.blind_key(code)
    }

    /// Presses a key before the newest state was drawn.
    pub fn blind_key(&mut self, code: KeyCode) -> Vec<Effect> {
        self.press(KeyEvent::from(code), Duration::from_secs(1))
    }

    /// Presses a key this soon after the first look at the screen.
    pub fn key_after(&mut self, milliseconds: u64, code: KeyCode) -> Vec<Effect> {
        self.buffer();
        self.press(KeyEvent::from(code), Duration::from_millis(milliseconds))
    }

    /// The screen is always drawn at the same time.
    fn press(&mut self, event: KeyEvent, after: Duration) -> Vec<Effect> {
        self.app.on_key(event, now() + after)
    }

    pub fn ctrl(&mut self, c: char) -> Vec<Effect> {
        self.buffer();
        let event = KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL);
        self.press(event, Duration::from_secs(1))
    }

    /// Presses one key per character and returns all effects.
    pub fn keys(&mut self, text: &str) -> Vec<Effect> {
        text.chars()
            .flat_map(|c| self.key(KeyCode::Char(c)))
            .collect()
    }

    /// Types a command and runs it.
    pub fn command(&mut self, text: &str) -> Vec<Effect> {
        let mut effects = self.keys(text);
        effects.extend(self.key(ENTER));
        effects
    }

    pub fn buffer(&self) -> Buffer {
        let (width, height) = self.size;
        let mut terminal = Terminal::new(TestBackend::new(width, height)).expect("test terminal");
        let frame = terminal
            .draw(|frame| self.app.draw(frame, now()))
            .expect("drawing never fails");
        frame.buffer.clone()
    }

    pub fn lines(&self) -> Vec<String> {
        lines(&self.buffer())
    }

    pub fn text(&self) -> String {
        self.lines().join("\n")
    }

    /// The line for messages and the prompt.
    pub fn bottom(&self) -> String {
        self.lines().pop().expect("a last line")
    }

    pub fn shows(&self, text: &str) -> bool {
        self.text().contains(text)
    }
}

pub fn lines(buffer: &Buffer) -> Vec<String> {
    let area = buffer.area;
    let line = |y| {
        let cells = (0..area.width).map(|x| buffer[(x, y)].symbol());
        cells.collect::<String>().trim_end().to_string()
    };
    (0..area.height).map(line).collect()
}

/// Shows its cursor, its filter and the last command, and reacts to a few keys.
#[derive(Default)]
struct Probe {
    available: Vec<Cmd>,
    cursor: usize,
    filter: String,
    last: Option<Cmd>,
    notice: Option<String>,
}

impl Screen for Probe {
    fn draw(&self, frame: &mut Frame, area: Rect, view: &View) {
        let text = format!(
            "cursor={} filter=<{}> last={:?} stories={}",
            self.cursor,
            self.filter,
            self.last,
            view.snapshot.stories.len()
        );
        frame.render_widget(text, area);
    }

    fn on_cmd(&mut self, cmd: Cmd, _: &Snapshot) -> Vec<Effect> {
        self.last = Some(cmd);
        match cmd {
            Cmd::MoveDown => self.cursor += 1,
            Cmd::CardRight => return vec![act(0, move_story("PAY-129"), false)],
            Cmd::Browser => self.notice = Some("Nothing\nto open.".into()),
            _ => {}
        }
        Vec::new()
    }

    fn available(&self, _: &Snapshot) -> Vec<Cmd> {
        self.available.clone()
    }

    fn set_filter(&mut self, filter: &str) {
        self.filter = filter.into();
    }

    fn take_notice(&mut self) -> Option<String> {
        self.notice.take()
    }
}

pub fn probe_pages() -> Vec<Page> {
    let probe = |available: &[Cmd]| {
        Box::new(Probe {
            available: available.to_vec(),
            ..Probe::default()
        })
    };
    vec![
        Page::new(ScreenId::Work, "My work", probe(&[Cmd::StartAgent])),
        Page::new(ScreenId::Board, "Board", probe(&[Cmd::CardRight])),
    ]
}
