//! A shell with made-up data, and a screen that shows what reaches it.

use std::future::Future;
use std::time::Duration;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use cruisectl::demo;
use cruisectl::domain::work::{Hold, Phase, Spent, Step, WorkId, WorkView};
use cruisectl::domain::{Action, Content, Snapshot, Status, StatusId, StoryKey, Subject};
use cruisectl::ports::{Ask, GitHubAsk};
use cruisectl::protocol::{ActionOutcome, PROTOCOL, ToEngine, ToUi, UndoOffer};
use cruisectl::ui::app::{App, Effect};
use cruisectl::ui::hits::{Pane, Spot};
use cruisectl::ui::keymap::KeyMap;
use cruisectl::ui::screens::{Page, Screen, View};
use cruisectl::ui::text::width;
use cruisectl::ui::{Cmd, ScreenId};
use jiff::{SignedDuration, Timestamp};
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
    let github = wait(ports.github.fetch(&GitHubAsk::default()));
    let github = github.expect("demo GitHub answers").data.expect("data");
    Snapshot {
        revision: 1,
        demo: true,
        account: None,
        me: jira.me,
        board: jira.board,
        sprints: jira.sprints,
        columns: jira.columns,
        stories: jira.stories,
        unsaved: Vec::new(),
        edits: Vec::new(),
        posts: Vec::new(),
        elsewhere: 0,
        denied: jira.denied,
        github_me: github.me,
        repos: github.repos,
        prs: github.prs,
        runs: github.runs,
        sessions: wait(ports.agents.sessions()).expect("demo agents answer"),
        shells: Vec::new(),
        works: Some(Vec::new()),
        pending: Vec::new(),
        putting_back: Vec::new(),
        under_way: Vec::new(),
        doubts: Vec::new(),
        texts: Vec::new(),
        reviews: Vec::new(),
        cancelled: Vec::new(),
        ended: Vec::new(),
        is_cut: false,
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

/// Agents go on with two stories by themselves, and a third one needs the user.
pub fn with_works(snapshot: Snapshot) -> Snapshot {
    let doing = Phase::Doing(Step::Build);
    let works = [
        ("PAY-151", doing, None),
        ("PAY-155", doing, None),
        ("PAY-158", doing, Some(Hold::Paused)),
    ];
    showing_works(snapshot, &works)
}

pub fn showing_works(snapshot: Snapshot, works: &[(&str, Phase, Option<Hold>)]) -> Snapshot {
    let work = |(number, (story, phase, hold)): (u128, &(&str, Phase, Option<Hold>))| WorkView {
        id: WorkId(uuid::Uuid::from_u128(number)),
        account: None,
        me: Some("U_alex".into()),
        story: StoryKey((*story).into()),
        repo: "shop/billing-api".into(),
        branch: format!("feat/{story}"),
        agent: Some("claude".into()),
        phase: *phase,
        step: None,
        hold: hold.clone(),
        wait: None,
        since: now(),
        round: 0,
        pr: None,
        spent: Spent::default(),
        place: None,
        trouble: None,
        last_run: None,
        has_begun: *phase != Phase::Queued,
        left: None,
    };
    Snapshot {
        works: Some((1..).zip(works).map(work).collect()),
        ..snapshot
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
        account: None,
        action,
        confirmed,
    })
}

pub fn asks(id: u64) -> ToUi {
    let text = format!("Question {id}?");
    outcome(id, ActionOutcome::NeedsConfirmation(text))
}

/// The number that the engine gives the change in [`can_undo`].
pub const CHANGE: u64 = 40;

/// The engine offers to undo what the action with this number did.
pub fn can_undo(request: u64, what: &str) -> ToUi {
    ToUi::CanUndo(Some(UndoOffer {
        change: CHANGE,
        request,
        what: what.into(),
    }))
}

/// Takes back what [`can_undo`] offers.
pub fn undo() -> Action {
    Action::undo(CHANGE)
}

/// A probe that has sent two actions, with the IDs 1 and 2.
pub fn two_on_their_way() -> Ui {
    let mut ui = Ui::probes();
    ui.app.on_message(can_undo(0, "PAY-1 to Done"));
    assert_eq!(
        ui.keys("Lu"),
        [act(1, move_story("PAY-129"), false), act(2, undo(), false)]
    );
    ui
}

pub struct Ui {
    pub app: App,
    pub size: (u16, u16),
    /// How often the mouse was used, so that every click has its own time.
    clicks: u64,
}

pub const LEFT: MouseEventKind = MouseEventKind::Down(MouseButton::Left);
pub const RIGHT: MouseEventKind = MouseEventKind::Down(MouseButton::Right);

impl Ui {
    pub fn with(app: App) -> Self {
        Self {
            app,
            size: (80, 24),
            clicks: 0,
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

    /// Uses the mouse this long after the first look, without looking again.
    pub fn blind_mouse(
        &mut self,
        kind: MouseEventKind,
        (column, row): (u16, u16),
        milliseconds: u64,
    ) -> Vec<Effect> {
        let modifiers = KeyModifiers::NONE;
        let event = MouseEvent {
            kind,
            column,
            row,
            modifiers,
        };
        let after = Duration::from_millis(milliseconds);
        self.app.on_mouse(event, now() + after)
    }

    /// Looks, and uses the mouse long after the last time.
    pub fn mouse(&mut self, kind: MouseEventKind, place: (u16, u16)) -> Vec<Effect> {
        self.buffer();
        self.clicks += 1;
        self.blind_mouse(kind, place, self.clicks * 1000)
    }

    /// Lets the open view read from GitHub what it shows.
    pub fn read(&mut self) {
        self.read_changed(|_| {});
    }

    /// The same, but GitHub has something else than in the demo.
    pub fn read_changed(&mut self, change: impl Fn(&mut Content)) {
        let github = demo::ports(now()).github;
        while let Some((ask, at)) = self.looks_for(now()) {
            let answer = wait(github.look(&at));
            let answer = answer.map(|mut content| {
                change(&mut content);
                Box::new(content)
            });
            let answer = answer.map_err(|error| error.to_string());
            self.app.on_message(ToUi::Look { ask, at, answer });
        }
    }

    /// The question that the open view asks now.
    pub fn looks_for(&mut self, at: Timestamp) -> Option<(u64, Subject)> {
        self.buffer();
        let mut looks = self.app.on_tick(at).into_iter().filter_map(|x| match x {
            Effect::Send(ToEngine::Look { ask, at }) => Some((ask, at)),
            _ => None,
        });
        looks.next_back()
    }

    /// Clicks on the first place with this text.
    pub fn click(&mut self, text: &str) -> Vec<Effect> {
        self.mouse(LEFT, self.place_of(text))
    }

    /// Two clicks on the same place, 100 ms apart.
    pub fn double_click(&mut self, text: &str) -> Vec<Effect> {
        let place = self.place_of(text);
        let mut effects = self.mouse(LEFT, place);
        self.buffer();
        effects.extend(self.blind_mouse(LEFT, place, self.clicks * 1000 + 100));
        effects
    }

    pub fn right_click(&mut self, text: &str) -> Vec<Effect> {
        self.mouse(RIGHT, self.place_of(text))
    }

    /// Where the text starts on the screen.
    pub fn place_of(&self, text: &str) -> (u16, u16) {
        self.places_of(text)
            .first()
            .copied()
            .unwrap_or_else(|| panic!("no {text:?} in\n{}", self.text()))
    }

    /// Every place where the text starts, from the top.
    pub fn places_of(&self, text: &str) -> Vec<(u16, u16)> {
        let buffer = self.buffer();
        let rows = 0..buffer.area.height;
        rows.flat_map(|y| {
            let (row, columns) = row_with_columns(&buffer, y);
            let starts = row.match_indices(text).map(|(at, _)| (columns[at], y));
            starts.collect::<Vec<_>>()
        })
        .collect()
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
        self.buffer_at(now())
    }

    pub fn buffer_at(&self, now: Timestamp) -> Buffer {
        let (width, height) = self.size;
        let mut terminal = Terminal::new(TestBackend::new(width, height)).expect("test terminal");
        let frame = terminal
            .draw(|frame| self.app.draw(frame, now))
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

/// The text of a row, and the column of each of its bytes. A wide character
/// takes two columns, but is there only once.
fn row_with_columns(buffer: &Buffer, y: u16) -> (String, Vec<u16>) {
    let (mut text, mut columns, mut x) = (String::new(), Vec::new(), 0);
    while x < buffer.area.width {
        let symbol = buffer[(x, y)].symbol();
        text.push_str(symbol);
        columns.resize(text.len(), x);
        x += u16::try_from(width(symbol)).expect("narrow").max(1);
    }
    (text, columns)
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

    fn plan(&self, cmd: Cmd, _: &Snapshot) -> Option<Action> {
        (cmd == Cmd::CardRight).then(|| move_story("PAY-129"))
    }

    fn select(&mut self, _: &Spot, _: &Snapshot) -> bool {
        false
    }

    fn wheel(&mut self, _: &Pane, _: isize, _: &Snapshot) {}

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

/// With more stories than fit into a window.
pub fn long() -> Snapshot {
    let mut data = snapshot();
    let first = data.stories.iter().find(|s| s.key.0 == "PAY-155").cloned();
    let first = first.expect("a story");
    data.stories
        .extend((1..=30).map(|n| cruisectl::domain::Story {
            key: StoryKey(format!("PAY-9{n:02}")),
            rank: 1000 + n,
            ..first.clone()
        }));
    data
}
