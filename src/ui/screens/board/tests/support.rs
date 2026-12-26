//! The app with the board open, and made-up sprints.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use jiff::{SignedDuration, Timestamp};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;

use crate::demo;
use crate::domain::{
    Action, BoardKind, IssueId, Person, Pr, Readiness, RemarkHead, RemarkId, RemarkKind, Snapshot,
    Sprint, Story, StoryKey, samples,
};
use crate::ports::{Ask, GitHubAsk};
use crate::protocol::{ActionOutcome, PROTOCOL, ToEngine, ToUi};
use crate::ui::ScreenId;
use crate::ui::app::{App, Effect};
use crate::ui::keymap::KeyMap;
use crate::ui::screens::{Page, Screen};

pub const SMALL: (u16, u16) = (80, 24);
pub const LARGE: (u16, u16) = (160, 45);
const SPRINT: u64 = 1;

pub fn now() -> Timestamp {
    "2026-03-10T12:00:00Z".parse().expect("valid timestamp")
}

fn wait<T>(future: impl Future<Output = T>) -> T {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("runtime")
        .block_on(future)
}

/// The demo sprint, synced 20 seconds ago.
pub fn demo_sprint() -> Snapshot {
    let ports = demo::ports(now());
    let jira = wait(ports.jira.fetch(&Ask::everything())).expect("demo Jira answers");
    let jira = jira.data.expect("data");
    let github = wait(ports.github.fetch(&GitHubAsk::default()));
    let github = github.expect("demo GitHub answers").data.expect("data");
    Snapshot {
        me: jira.me,
        board: jira.board,
        sprints: jira.sprints,
        columns: jira.columns,
        stories: jira.stories,
        github_me: github.me,
        repos: github.repos,
        prs: github.prs,
        runs: github.runs,
        sessions: wait(ports.agents.sessions()).expect("demo agents answer"),
        synced_at: Some(now() - SignedDuration::from_secs(20)),
        ..nothing()
    }
}

/// The demo, but PAY-148 belongs to someone with a full name and has everything
/// that a card can say: a reason, a failed check and a working agent.
pub fn alarming_sprint(name: &str, commenter: &str) -> Snapshot {
    let demo = with(demo_sprint(), "PAY-148", |story| Story {
        assignee: Some(Person {
            name: name.into(),
            ..person("Alex")
        }),
        ..story
    });
    let prs = demo.prs.iter().cloned().map(|pr| {
        let remarks = if pr.id.number == 90 {
            Some(vec![RemarkHead {
                id: RemarkId("IC_1".into()),
                author: person(commenter),
                from_ai: false,
                kind: RemarkKind::Thread,
                at: now(),
                place: None,
                open: true,
                edited: None,
                thread: None,
            }])
        } else {
            pr.remarks.clone()
        };
        Pr { remarks, ..pr }
    });
    Snapshot {
        prs: prs.collect(),
        ..demo
    }
}

/// Before anything was ever fetched.
pub fn nothing() -> Snapshot {
    Snapshot {
        account: None,
        revision: 1,
        demo: true,
        me: person("Alex"),
        board: BoardKind::Sprints,
        sprints: Vec::new(),
        columns: Vec::new(),
        stories: Vec::new(),
        unsaved: Vec::new(),
        edits: Vec::new(),
        posts: Vec::new(),
        elsewhere: 0,
        denied: Vec::new(),
        github_me: None,
        repos: Vec::new(),
        prs: Vec::new(),
        runs: Vec::new(),
        sessions: Vec::new(),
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
        synced_at: None,
        problems: Vec::new(),
        pauses: Vec::new(),
    }
}

/// A sprint with these columns and cards, ranked in the given order.
pub fn sprint(columns: &[&str], cards: &[(&str, &str)]) -> Snapshot {
    let story = |(rank, (name, column)): (u32, &(&str, &str))| Story {
        rank,
        ..story(name, column)
    };
    Snapshot {
        sprints: vec![Sprint {
            id: SPRINT,
            name: "Sprint 1".into(),
            goal: String::new(),
            ends: None,
            active: true,
        }],
        columns: samples::columns(columns),
        stories: (1..).zip(cards).map(story).collect(),
        synced_at: Some(now()),
        ..nothing()
    }
}

/// `count` cards, `PAY-1` and up, in the first of three columns.
pub fn tall_sprint(count: usize) -> Snapshot {
    let names: Vec<String> = (1..=count).map(|n| format!("PAY-{n}")).collect();
    let cards: Vec<(&str, &str)> = names.iter().map(|name| (name.as_str(), "A")).collect();
    sprint(&["A", "B", "C"], &cards)
}

pub fn story(name: &str, column: &str) -> Story {
    Story {
        id: IssueId(format!("id of {name}")),
        key: key(name),
        title: format!("Title of {name}"),
        kind: "Story".into(),
        status: samples::status(column),
        epic: None,
        sub_task_of: None,
        assignee: Some(person("Alex")),
        points: Some(3.0),
        sprint: Some(SPRINT),
        rank: 1,
        description: String::new(),
        criteria: Vec::new(),
        comments: Vec::new(),
        readiness: Readiness::Unknown,
        updated: None,
        mark: None,
    }
}

pub fn person(name: &str) -> Person {
    Person {
        id: name.to_lowercase(),
        name: name.into(),
    }
}

pub fn key(name: &str) -> StoryKey {
    StoryKey(name.into())
}

/// The snapshot with one story changed.
pub fn with(snapshot: Snapshot, name: &str, change: impl Fn(Story) -> Story) -> Snapshot {
    let stories = snapshot.stories.into_iter();
    let stories = stories.map(|story| {
        if story.key.0 == name {
            change(story)
        } else {
            story
        }
    });
    Snapshot {
        stories: stories.collect(),
        ..snapshot
    }
}

/// The snapshot as the engine sends it when a story is on its way.
pub fn moved(snapshot: Snapshot, name: &str, to: &str) -> Snapshot {
    let snapshot = with(snapshot, name, |story| Story {
        status: samples::status(to),
        ..story
    });
    Snapshot {
        pending: vec![key(name)],
        ..snapshot
    }
}

pub fn without(snapshot: Snapshot, name: &str) -> Snapshot {
    let stories = snapshot.stories.into_iter();
    Snapshot {
        stories: stories.filter(|story| story.key.0 != name).collect(),
        ..snapshot
    }
}

pub fn move_to(id: u64, name: &str, to: &str, confirmed: bool) -> Effect {
    Effect::Send(ToEngine::Act {
        id,
        account: None,
        action: Action::move_story(key(name), samples::status(to).id),
        confirmed,
    })
}

pub struct Ui {
    pub app: App,
    pub size: (u16, u16),
}

impl Ui {
    pub fn showing(snapshot: Snapshot, size: (u16, u16)) -> Self {
        let mut app = App::new(KeyMap::default());
        app.on_message(ToUi::Welcome {
            protocol: PROTOCOL,
            version: env!("CARGO_PKG_VERSION").into(),
            busy: 0,
        });
        let mut ui = Self { app, size };
        ui.sync(snapshot);
        ui.keys(":board");
        ui.key(KeyCode::Enter);
        ui.buffer();
        ui
    }

    /// As the program does it: every message and key is followed by a frame.
    pub fn sync(&mut self, snapshot: Snapshot) {
        self.app.on_message(ToUi::Snapshot(Box::new(snapshot)));
        self.buffer();
    }

    pub fn outcome(&mut self, id: u64, outcome: ActionOutcome) {
        self.app.on_message(ToUi::Outcome { id, outcome });
        self.buffer();
    }

    pub fn key(&mut self, code: KeyCode) -> Vec<Effect> {
        self.press(KeyEvent::new(code, KeyModifiers::NONE))
    }

    pub fn ctrl(&mut self, c: char) -> Vec<Effect> {
        self.press(KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL))
    }

    /// Presses one key per character and returns all effects.
    pub fn keys(&mut self, text: &str) -> Vec<Effect> {
        text.chars()
            .flat_map(|c| self.key(KeyCode::Char(c)))
            .collect()
    }

    fn press(&mut self, event: KeyEvent) -> Vec<Effect> {
        let effects = self.app.on_key(event, jiff::Timestamp::UNIX_EPOCH);
        self.buffer();
        effects
    }

    /// Filters and keeps the filter.
    pub fn filter(&mut self, text: &str) {
        self.keys("/");
        self.keys(text);
        self.key(KeyCode::Enter);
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
        let buffer = self.buffer();
        let row = |y| row(&buffer, 0, y).trim_end().to_string();
        (0..buffer.area.height).map(row).collect()
    }

    pub fn text(&self) -> String {
        self.lines().join("\n")
    }

    pub fn shows(&self, text: &str) -> bool {
        self.text().contains(text)
    }

    pub fn bottom(&self) -> String {
        let last = self.lines().pop().expect("a last line");
        last.trim().to_string()
    }

    /// The key on the card with the thick edge.
    pub fn card(&self) -> Option<String> {
        let buffer = self.buffer();
        let (x, y) = find(&buffer, "┃")?;
        let text = row(&buffer, x + 1, y);
        text.split_whitespace().next().map(String::from)
    }

    /// The name and count above the thick line.
    pub fn column(&self) -> String {
        let buffer = self.buffer();
        let (x, y) = find(&buffer, "━").expect("one column has the cursor");
        let end = (x..buffer.area.width).find(|x| buffer[(*x, y)].symbol() != "━");
        let end = end.unwrap_or(buffer.area.width);
        let label: String = (x..end).map(|x| buffer[(x, y - 1)].symbol()).collect();
        label.split_whitespace().collect::<Vec<_>>().join(" ")
    }
}

fn row(buffer: &Buffer, from: u16, y: u16) -> String {
    let cells = (from..buffer.area.width).map(|x| buffer[(x, y)].symbol());
    cells.collect()
}

pub fn find(buffer: &Buffer, symbol: &str) -> Option<(u16, u16)> {
    let area = buffer.area;
    (0..area.height)
        .flat_map(|y| (0..area.width).map(move |x| (x, y)))
        .find(|place| buffer[*place].symbol() == symbol)
}

/// The board alone, for what the app asks it.
pub fn board() -> Box<dyn Screen> {
    let pages: Vec<Page> = crate::ui::screens::all();
    let page = pages.into_iter().find(|page| page.id == ScreenId::Board);
    page.expect("the board is registered").screen
}

/// The text of one card, on a board with four columns.
pub fn alone(snapshot: Snapshot, name: &str, width: u16) -> String {
    let stories = snapshot.stories.into_iter();
    let ui = Ui::showing(
        Snapshot {
            stories: stories.filter(|story| story.key.0 == name).collect(),
            ..snapshot
        },
        (width, 24),
    );
    let lines = ui.lines();
    let card = lines.iter().filter_map(|line| line.split_once('┃'));
    let card = card.map(|(_, text)| text.split("No cards").next().unwrap_or(text));
    card.map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
        .collect::<Vec<_>>()
        .join(" / ")
}
