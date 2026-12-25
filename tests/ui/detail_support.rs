//! A list that names what is under its cursor, and changes to the demo sprint.

use cruisectl::domain::*;
use cruisectl::protocol::ToUi;
use cruisectl::ui::app::{App, Effect};
use cruisectl::ui::hits::{Pane, Spot};
use cruisectl::ui::keymap::KeyMap;
use cruisectl::ui::screens::{Page, Screen, View};
use cruisectl::ui::{Cmd, ScreenId};
use jiff::{SignedDuration, Timestamp};
use ratatui::Frame;
use ratatui::layout::Rect;

use super::support::*;

pub const REPO: &str = "shop/billing-api";

pub fn story(number: u32) -> ItemRef {
    ItemRef::Story(StoryKey(format!("PAY-{number}")))
}

pub fn pr_id(number: u32) -> PrId {
    PrId {
        repo: REPO.into(),
        number,
    }
}

pub fn pr(number: u32) -> ItemRef {
    ItemRef::Pr(pr_id(number))
}

pub fn ago(minutes: i64) -> Timestamp {
    now() - SignedDuration::from_mins(minutes)
}

pub fn person(name: &str) -> Person {
    Person {
        id: name.to_lowercase(),
        name: name.into(),
    }
}

/// The demo sprint after a change.
pub fn with(change: impl FnOnce(&mut Snapshot)) -> Snapshot {
    let mut snapshot = snapshot();
    change(&mut snapshot);
    snapshot
}

pub fn pr_in(s: &mut Snapshot, number: u32) -> &mut Pr {
    let id = pr_id(number);
    let mut prs = s.prs.iter_mut();
    prs.find(|pr| pr.id == id).expect("a known pull request")
}

pub fn session_in(s: &mut Snapshot, number: u32) -> &mut Session {
    let key = StoryKey(format!("PAY-{number}"));
    let mut sessions = s.sessions.iter_mut();
    let session = sessions.find(|session| session.story == key);
    session.expect("a known session")
}

pub fn waiting(wants: Wants) -> SessionState {
    SessionState::Waiting(Why {
        wants,
        text: String::new(),
    })
}

/// A second, older pull request for PAY-142.
pub fn two_prs() -> Snapshot {
    with(|s| {
        let first = pr_in(s, 88).clone();
        s.prs.push(Pr {
            id: pr_id(77),
            title: "Prepare the webhook queue".into(),
            remarks: Some(Vec::new()),
            updated: ago(600),
            ..first
        });
    })
}

/// Two rows of text around the items, so that a wrong row is noticed.
pub struct List {
    items: Vec<ItemRef>,
    cursor: usize,
    filter: String,
}

impl Screen for List {
    fn draw(&self, frame: &mut Frame, area: Rect, _: &View) {
        let row = |(index, item): (usize, &ItemRef)| {
            let mark = if index == self.cursor { ">" } else { " " };
            format!("{mark} list {item:?}\n")
        };
        let rows: String = self.items.iter().enumerate().map(row).collect();
        frame.render_widget(format!("filter=<{}>\n{rows}", self.filter), area);
    }

    fn on_cmd(&mut self, cmd: Cmd, _: &Snapshot) -> Vec<Effect> {
        match cmd {
            Cmd::MoveDown => self.cursor += 1,
            Cmd::CardRight => return vec![act(0, move_story("PAY-129"), false)],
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
        vec![Cmd::StartAgent]
    }

    fn set_filter(&mut self, filter: &str) {
        self.filter = filter.into();
    }

    fn current(&self, _: &Snapshot) -> Option<ItemRef> {
        self.items.get(self.cursor).cloned()
    }
}

/// A list of the items, with the cursor on the first one.
pub fn list(snapshot: Snapshot, items: &[ItemRef]) -> Ui {
    list_with(KeyMap::default(), snapshot, items)
}

pub fn list_with(keymap: KeyMap, snapshot: Snapshot, items: &[ItemRef]) -> Ui {
    let page = |id, name| {
        let list = List {
            items: items.to_vec(),
            cursor: 0,
            filter: String::new(),
        };
        Page::new(id, name, Box::new(list))
    };
    let pages = vec![
        page(ScreenId::Work, "My work"),
        page(ScreenId::Board, "Board"),
    ];
    let mut ui = Ui::with(App::with_screens(keymap, pages));
    ui.app.on_message(same_version());
    show(&mut ui, snapshot);
    ui
}

/// The open view of an item.
pub fn detail(snapshot: Snapshot, item: ItemRef) -> Ui {
    let mut ui = list(snapshot, &[item]);
    ui.key(ENTER);
    ui
}

pub fn show(ui: &mut Ui, snapshot: Snapshot) {
    ui.app.on_message(ToUi::Snapshot(Box::new(snapshot)));
}

/// The lines between the header and the message line.
pub fn body(ui: &Ui) -> Vec<String> {
    let lines = ui.lines();
    lines[4..lines.len() - 1].to_vec()
}

/// The keys listed at the top.
pub fn hints(ui: &Ui) -> String {
    ui.lines().swap_remove(2)
}

/// The line with the cursor.
pub fn cursor(ui: &Ui) -> String {
    let marked = body(ui).into_iter().find(|line| line.starts_with('▌'));
    marked.unwrap_or_else(|| panic!("no cursor in\n{}", ui.text()))
}

/// The texts drawn reversed in the line with the names of the tabs.
pub fn open_tab(ui: &Ui) -> String {
    let buffer = ui.buffer();
    let y = 5;
    let cells = (0..buffer.area.width).map(|x| &buffer[(x, y)]);
    let reversed = cells.filter(|cell| {
        let modifier = cell.modifier;
        modifier.contains(ratatui::style::Modifier::REVERSED)
    });
    let text: String = reversed.map(ratatui::buffer::Cell::symbol).collect();
    text.trim().to_string()
}

/// A tab in a window high enough for all of it.
pub fn tab(s: Snapshot, item: ItemRef, number: &str) -> Ui {
    tab_with(s, item, number, |_| {})
}

/// The same, but GitHub has something else than in the demo.
pub fn tab_with(s: Snapshot, item: ItemRef, number: &str, change: impl Fn(&mut Content)) -> Ui {
    let mut ui = detail(s, item);
    ui.size = (80, 90);
    ui.keys(number);
    ui.read_changed(change);
    ui
}

/// Answers the question about the changes of the older one of [`two_prs`].
pub fn read_older(ui: &mut Ui) {
    let (ask, at) = ui.looks_for(now()).expect("a question");
    assert_eq!(at, Subject::Changes(pr_id(77)));
    let file = FileChange {
        path: "src/queue.rs".into(),
        old_path: None,
        kind: ChangeKind::Modified,
        added: 1,
        removed: 0,
        body: rows(&[(RowKind::Added, Some(2), "use crate::hook;")]),
    };
    let changes = Changes {
        head: Sha("0123abc".into()),
        files: vec![file],
        is_cut: false,
    };
    let answer = Ok(Box::new(Content::Changes(changes)));
    ui.app.on_message(ToUi::Look { ask, at, answer });
}

/// Changes the files of a pull request, but nothing else.
pub fn files(change: impl Fn(&mut Vec<FileChange>)) -> impl Fn(&mut Content) {
    move |content| {
        if let Content::Changes(changes) = content {
            change(&mut changes.files);
        }
    }
}

/// Changes the threads of a pull request, but nothing else.
pub fn threads(change: impl Fn(&mut Vec<Thread>)) -> impl Fn(&mut Content) {
    move |content| {
        if let Content::Talk(talk) = content {
            change(&mut talk.threads);
        }
    }
}

/// Another log of the first job that failed, in which nobody found a message.
pub fn log_of(lines: Vec<String>) -> impl Fn(&mut Content) {
    move |content| {
        if let Content::Failure(failure) = content {
            let line = |text: &String| LogLine {
                at: None,
                kind: LineKind::Plain,
                text: text.clone(),
            };
            failure.jobs[0].finding = None;
            failure.jobs[0].log.lines = lines.iter().map(line).collect();
            failure.jobs[0].log.before = Some(0);
        }
    }
}

/// A change with one place and these rows.
pub fn rows(rows: &[(RowKind, Option<u32>, &str)]) -> ChangeBody {
    let row = |(kind, line, text): &(RowKind, Option<u32>, &str)| Row {
        kind: *kind,
        old: line.filter(|_| *kind != RowKind::Added),
        new: line.filter(|_| *kind != RowKind::Removed),
        text: (*text).into(),
    };
    ChangeBody::Rows(vec![Hunk {
        header: "@@ -1 +1 @@".into(),
        lines: rows.iter().map(row).collect(),
    }])
}

/// The value next to a label.
pub fn value(ui: &Ui, label: &str) -> String {
    let lines = body(ui);
    let mut texts = lines.iter().map(|line| line.trim_matches(['▌', ' ']));
    let found = texts.find_map(|line| line.strip_prefix(label));
    let found = found.unwrap_or_else(|| panic!("no {label} in\n{}", ui.text()));
    found.trim().to_string()
}

/// A check of #83 that ended like this in a run of GitHub Actions, or elsewhere.
pub fn check(name: &str, state: CheckState, run: Option<u64>) -> Check {
    Check {
        name: name.into(),
        workflow: None,
        workflow_id: None,
        event: None,
        pr: None,
        app: None,
        run,
        attempt: None,
        state,
        need: Need::Optional,
        job: None,
        url: None,
        at: Some(ago(60)),
    }
}

/// A run of the only workflow of #83, without its jobs.
pub fn run_of(id: u64, state: RunState, head: &str, minutes: i64) -> Run {
    let mut data = snapshot();
    let pr = pr_in(&mut data, 83).clone();
    Run {
        id,
        repo: pr.id.repo,
        workflow: "CI".into(),
        series: "7".into(),
        branch: pr.branch,
        head: Sha(head.into()),
        pr: None,
        state,
        jobs: None,
        at: ago(minutes),
        ..data.runs[0].clone()
    }
}
