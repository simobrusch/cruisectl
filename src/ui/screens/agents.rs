//! What runs in terminals: the sessions of coding agents and the user's shells.

use std::path::Path;

use jiff::Timestamp;
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use uuid::Uuid;

use super::list::{Entry, ListState};
use super::table::{Column, Group, Table};
use super::words::{Mark, age, needs_user, notice, session_mark, story_title};
use super::{Screen, View};
use crate::domain::{Action, ItemRef, Session, SessionState, Shell, Snapshot, Story};
use crate::ui::Cmd;
use crate::ui::app::Effect;
use crate::ui::hits::{Pane, Spot};
use crate::ui::text::{clean, cut_rows, wrap};
use crate::ui::theme::Theme;

const COLUMNS: [Column; 6] = [
    Column::Left,
    Column::Left,
    Column::Title,
    Column::Left,
    Column::Left,
    Column::Right,
];
const EMPTY: &str = "Nothing runs yet. Type :shell to open a shell.";
/// So many rows of the list stay beside the notes.
const LEAST_LIST: u16 = 6;
/// Behind the state of those that there is something to know about.
const NOTED: &str = " · note";

pub(super) fn screen() -> Box<dyn Screen> {
    Box::new(Agents {
        list: ListState::new(),
        notice: None,
    })
}

struct Agents {
    list: ListState<Uuid>,
    notice: Option<String>,
}

/// A session or a shell.
struct Row<'a> {
    id: Uuid,
    /// The name of the program.
    what: String,
    title: String,
    place: String,
    state: &'a SessionState,
    since: Timestamp,
    notes: &'a [String],
}

impl Entry for Row<'_> {
    type Id = Uuid;

    fn id(&self) -> Uuid {
        self.id
    }

    fn spot(&self) -> Spot {
        Spot::Session(self.id)
    }

    fn texts(&self) -> Vec<&str> {
        let mark = session_mark(self.state, Theme::default());
        vec![&self.what, &self.title, &self.place, mark.word]
    }
}

impl<'a> Row<'a> {
    fn of_agent(session: &'a Session, s: &Snapshot) -> Self {
        let title = story(session, s).map_or_else(String::new, story_title);
        let title = format!("{}  {title}", clean(&s.story_of(session)));
        Self {
            id: session.id,
            what: clean(&session.agent),
            title: title.trim_end().into(),
            place: clean(&session.repo),
            state: &session.state,
            since: session.since,
            notes: &session.notes,
        }
    }

    fn of_shell(shell: &'a Shell) -> Self {
        Self {
            id: shell.id,
            what: "shell".into(),
            title: folder_name(&shell.folder),
            place: String::new(),
            state: &shell.state,
            since: shell.since,
            notes: &shell.notes,
        }
    }

    /// What it waits for or why it failed, and what the engine has to say.
    fn remarks(&self) -> Vec<String> {
        let own = match self.state {
            SessionState::Waiting(why) => Some(&why.text),
            SessionState::Failed(why) => Some(why),
            _ => None,
        };
        let all = own.into_iter().chain(self.notes);
        let all = all
            .map(|text| clean(text))
            .filter(|text| !text.trim().is_empty());
        all.collect()
    }
}

fn folder_name(folder: &Path) -> String {
    clean(&folder.to_string_lossy())
}

impl Screen for Agents {
    fn draw(&self, frame: &mut Frame, area: Rect, view: &View) {
        let groups = groups(view.snapshot);
        self.list.update(groups.iter().flat_map(|g| &g.entries));
        let current = self.list.current();
        let mut rows = groups.iter().flat_map(|group| &group.entries);
        let remarks = rows.find(|row| Some(row.id) == current);
        let remarks = remarks.map_or_else(Vec::new, Row::remarks);
        let columns = usize::from(area.width);
        let rows = remarks.iter().flat_map(|text| wrap(text, columns));
        // With an empty row above them.
        let most = area.height.saturating_sub(LEAST_LIST + 1);
        let rows = cut_rows(rows.collect(), most.into(), columns);
        let [list, _, foot] = Layout::vertical([
            Constraint::Fill(1),
            Constraint::Length(u16::from(!rows.is_empty())),
            Constraint::Length(u16::try_from(rows.len()).unwrap_or(0)),
        ])
        .areas(area);
        let has_none = groups.iter().all(|group| group.entries.is_empty());
        let table = Table {
            list: &self.list,
            groups: &groups,
            columns: &COLUMNS,
            empty: has_none.then_some(EMPTY),
            wraps: false,
        };
        table.draw(frame, list, view, |row| cells(row, view));
        let rows: Vec<_> = rows.into_iter().map(Line::raw).collect();
        frame.render_widget(Paragraph::new(rows).style(view.theme.warning()), foot);
    }

    fn on_cmd(&mut self, cmd: Cmd, snapshot: &Snapshot) -> Vec<Effect> {
        self.update(snapshot);
        self.notice = None;
        if !self.list.on_cmd(cmd) {
            self.notice = notice(cmd, self.list.is_filtered());
        }
        Vec::new()
    }

    fn plan(&self, _: Cmd, _: &Snapshot) -> Option<Action> {
        None
    }

    fn available(&self, snapshot: &Snapshot) -> Vec<Cmd> {
        self.update(snapshot);
        let current = self.list.current();
        let groups = groups(snapshot);
        let mut rows = groups.iter().flat_map(|group| &group.entries);
        let row = rows.find(|row| Some(row.id) == current);
        let runs = row.is_some_and(|row| !row.state.is_over());
        let mut sessions = snapshot.sessions.iter();
        let has_story = sessions.any(|x| Some(x.id) == current && snapshot.is_of_site(x));
        let own = [
            (Cmd::Open, row.is_some()),
            (Cmd::Shell, true),
            (Cmd::Stop, runs),
            (Cmd::Story, has_story),
        ];
        let own = own
            .into_iter()
            .filter_map(|(cmd, works)| works.then_some(cmd));
        own.chain(self.list.hints()).collect()
    }

    fn set_filter(&mut self, filter: &str) {
        self.list.set_filter(filter);
    }

    fn select(&mut self, spot: &Spot, snapshot: &Snapshot) -> bool {
        self.update(snapshot);
        matches!(spot, Spot::Session(id) if self.list.go_to(id))
    }

    fn wheel(&mut self, _: &Pane, lines: isize, _: &Snapshot) {
        self.list.turn_wheel(lines);
    }

    fn session(&self, snapshot: &Snapshot) -> Option<Uuid> {
        self.update(snapshot);
        self.list.current()
    }

    fn take_notice(&mut self) -> Option<String> {
        self.notice.take()
    }
}

impl Agents {
    fn update(&self, snapshot: &Snapshot) {
        let groups = groups(snapshot);
        self.list.update(groups.iter().flat_map(|g| &g.entries));
    }
}

fn cells(row: &Row, view: &View) -> Vec<Span<'static>> {
    let Mark {
        symbol,
        word,
        style,
    } = session_mark(row.state, view.theme);
    let dim = view.theme.dim();
    let noted = if row.notes.is_empty() { "" } else { NOTED };
    let what = match view.numbers.get(&row.id) {
        Some(number) => format!("{} {number}", row.what),
        None => row.what.clone(),
    };
    vec![
        Span::styled(symbol, style),
        Span::raw(what),
        Span::raw(row.title.clone()),
        Span::styled(row.place.clone(), dim),
        Span::styled(format!("{word}{noted}"), style),
        Span::styled(age(view.now, row.since), dim),
    ]
}

fn groups(s: &Snapshot) -> Vec<Group<Row<'_>>> {
    let group = |name: &str, empty, belongs: &dyn Fn(&SessionState) -> bool| {
        let agents = s.sessions.iter().map(|session| Row::of_agent(session, s));
        let all = agents.chain(s.shells.iter().map(Row::of_shell));
        let entries: Vec<_> = all.filter(|row| belongs(row.state)).collect();
        Group {
            name: name.into(),
            note: entries.len().to_string(),
            entries,
            empty,
        }
    };
    vec![
        group("Needs you", "Nothing waits for you.", &needs_user),
        group("Running", "Nothing is running.", &SessionState::is_active),
        group("Ended", "Nothing has ended yet.", &SessionState::is_over),
    ]
}

fn story<'a>(session: &Session, s: &'a Snapshot) -> Option<&'a Story> {
    let mut stories = s.stories.iter().filter(|_| s.is_of_site(session));
    stories.find(|story| story.key == session.story)
}

/// The story of a session, or its pull request if the story is not known. Of
/// another site, there is neither.
pub(in crate::ui) fn story_of_session(session: &Session, s: &Snapshot) -> Option<ItemRef> {
    if !s.is_of_site(session) {
        return None;
    }
    let mut prs = s.prs.iter();
    let pr = prs.find(|pr| pr.story.as_ref() == Some(&session.story));
    match (story(session, s), pr) {
        (None, Some(pr)) => Some(ItemRef::Pr(pr.id.clone())),
        _ => Some(ItemRef::Story(session.story.clone())),
    }
}
