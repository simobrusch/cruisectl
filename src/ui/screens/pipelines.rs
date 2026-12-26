//! GitHub Actions runs, with the jobs and log lines of the one under the cursor.

mod details;
mod filter;
mod freshness;

use std::cell::Cell;
use std::collections::{BTreeSet, HashMap};

use jiff::Timestamp;
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::text::Span;
use ratatui::widgets::{Block, Borders, Padding, Paragraph};

use super::list::{Entry, ListState};
use super::looks::failure_of;
use super::table::{Column, Group, Table, draw_footer};
use super::words::{
    TO_THE_LEFT, TO_THE_RIGHT, age, count, link_mark, not_connected, notice, repo_name, run_event,
    run_mark, run_word, story_key,
};
use super::{Screen, View};
use crate::domain::{Action, ItemRef, Pr, Run, RunIndex, RunState, Snapshot, Subject};
use crate::ui::Cmd;
use crate::ui::app::Effect;
use crate::ui::hits::{Pane, Spot, Target};
use crate::ui::text::{clean, fit};

/// From this window width on, the details are beside the list.
const WIDE: u16 = 100;
const LIST_AT_MOST: u16 = 64;
const COLUMNS: [Column; 6] = [
    Column::Title,
    Column::Left,
    Column::Left,
    Column::Left,
    Column::Left,
    Column::Right,
];

pub(super) fn screen() -> Box<dyn Screen> {
    Box::new(Pipelines {
        list: ListState::new(),
        notice: None,
        shows_details: false,
        is_wide: Cell::new(false),
        midnight: Cell::new(Timestamp::MIN),
    })
}

struct Pipelines {
    list: ListState<u64>,
    notice: Option<String>,
    /// Whether the details take the place of the list in a narrow window.
    shows_details: bool,
    /// From the last frame, since commands come without a window and a clock.
    is_wide: Cell<bool>,
    midnight: Cell<Timestamp>,
}

struct Row<'a> {
    run: &'a Run,
    pr: Option<&'a Pr>,
    /// The pull request with its story, or the branch.
    place: String,
    /// What started it, if another row would look the same without that.
    event: Option<String>,
    /// Empty if all runs are of the same repo.
    repo: String,
    /// The user's ID on GitHub.
    me: Option<&'a String>,
}

impl Entry for Row<'_> {
    type Id = u64;

    fn id(&self) -> u64 {
        self.run.id
    }

    fn spot(&self) -> Spot {
        Spot::Item(ItemRef::Run(self.run.id))
    }

    fn texts(&self) -> Vec<&str> {
        let run = self.run;
        let texts = [&self.place, &run.workflow, &run.branch, &run.repo];
        let pr = self.pr.map(|pr| [&pr.title, &pr.author.name]);
        let all = texts.into_iter().chain(pr.into_iter().flatten());
        all.chain(&self.event).map(String::as_str).collect()
    }

    fn matches(&self, wanted: &str) -> bool {
        filter::matches(self, &self.texts(), wanted)
    }
}

impl Screen for Pipelines {
    fn draw(&self, frame: &mut Frame, area: Rect, view: &View) {
        self.is_wide.set(frame.area().width >= WIDE);
        let today = view
            .now
            .to_zoned_datetime(view.time_zone.clone())
            .start_of_day();
        self.midnight
            .set(today.map_or(Timestamp::MIN, |start| start.timestamp()));
        let groups = groups(view.snapshot, self.midnight.get());
        self.list.update(groups.iter().flat_map(|g| &g.entries));
        let current = self.list.current();
        let mut rows = groups.iter().flat_map(|g| &g.entries);
        let current = rows.find(|row| Some(row.run.id) == current);
        match current {
            Some(row) if self.is_wide.get() => {
                // The names of the repos need some room too, and so do the events.
                let mut rows = groups.iter().flat_map(|g| &g.entries);
                let has_events = rows.any(|row| row.event.is_some());
                let repo = if row.repo.is_empty() { 0 } else { 7 };
                let percent = 45 + repo + if has_events { 10 } else { 0 };
                let share = area.width.saturating_mul(percent) / 100;
                let list = Constraint::Length(LIST_AT_MOST.min(share));
                let [left, right] = Layout::horizontal([list, Constraint::Fill(1)])
                    .spacing(2)
                    .areas(area);
                self.draw_list(frame, left, view, &groups);
                let block = Block::new()
                    .borders(Borders::LEFT)
                    .border_style(view.theme.dim())
                    .padding(Padding::left(2));
                let inner = block.inner(right);
                frame.render_widget(block, right);
                draw_details(frame, inner, view, row);
            }
            Some(row) if self.shows_details => {
                let area = draw_footer(frame, area, view.theme, &self.list, false);
                draw_details(frame, area, view, row);
            }
            _ => self.draw_list(frame, area, view, &groups),
        }
    }

    fn on_cmd(&mut self, cmd: Cmd, snapshot: &Snapshot) -> Vec<Effect> {
        self.update(snapshot);
        self.notice = None;
        let (has_run, is_wide) = (self.list.current().is_some(), self.is_wide.get());
        match cmd {
            Cmd::PaneLeft | Cmd::PaneRight if has_run && is_wide => {
                self.notice = Some("Both panes are in view.".into());
            }
            Cmd::PaneRight if has_run && !self.shows_details => self.shows_details = true,
            Cmd::PaneLeft | Cmd::Back if has_run && !is_wide && self.shows_details => {
                self.shows_details = false;
            }
            _ if self.list.on_cmd(cmd) => {}
            Cmd::MoveLeft | Cmd::MoveRight if has_run && !is_wide => {
                let side = if self.shows_details {
                    TO_THE_LEFT
                } else {
                    TO_THE_RIGHT
                };
                self.notice = Some(side.into());
            }
            _ => self.notice = notice(cmd, self.list.is_filtered()),
        }
        Vec::new()
    }

    fn plan(&self, _: Cmd, _: &Snapshot) -> Option<Action> {
        None
    }

    fn available(&self, snapshot: &Snapshot) -> Vec<Cmd> {
        self.update(snapshot);
        let has_panes = !self.is_wide.get() && self.list.current().is_some();
        let pane = has_panes.then_some(if self.shows_details {
            Cmd::PaneLeft
        } else {
            Cmd::PaneRight
        });
        pane.into_iter().chain(self.list.hints()).collect()
    }

    fn select(&mut self, spot: &Spot, snapshot: &Snapshot) -> bool {
        self.update(snapshot);
        matches!(spot, Spot::Item(ItemRef::Run(id)) if self.list.go_to(id))
    }

    fn wheel(&mut self, _: &Pane, lines: isize, _: &Snapshot) {
        self.list.turn_wheel(lines);
    }

    fn set_filter(&mut self, filter: &str) {
        self.list.set_filter(filter);
    }

    fn current(&self, snapshot: &Snapshot) -> Option<ItemRef> {
        self.update(snapshot);
        self.list.current().map(ItemRef::Run)
    }

    fn looks_at(&self, snapshot: &Snapshot) -> Vec<Subject> {
        self.update(snapshot);
        let current = self.list.current();
        let is_shown = self.is_wide.get() || self.shows_details;
        let mut runs = snapshot.runs.iter();
        let run = runs.find(|run| Some(run.id) == current);
        let failed = run.filter(|run| is_shown && run.state.has_failed());
        failed.map(failure_of).into_iter().collect()
    }

    fn says_not_connected(&self, snapshot: &Snapshot) -> bool {
        self.update(snapshot);
        let is_empty = !self.list.is_filtered() && self.list.current().is_none();
        is_empty && not_connected(snapshot, "GitHub").is_some()
    }

    fn take_notice(&mut self) -> Option<String> {
        self.notice.take()
    }
}

impl Pipelines {
    fn update(&self, snapshot: &Snapshot) {
        let groups = groups(snapshot, self.midnight.get());
        self.list.update(groups.iter().flat_map(|g| &g.entries));
    }

    fn draw_list(&self, frame: &mut Frame, area: Rect, view: &View, groups: &[Group<Row>]) {
        let s = view.snapshot;
        let empty = freshness::empty_text(s);
        let note = freshness::note(s, view.now).map(|note| fit(&note, area.width.into()));
        let height = u16::from(note.is_some());
        let [top, area] =
            Layout::vertical([Constraint::Length(height), Constraint::Fill(1)]).areas(area);
        if let Some(note) = note {
            frame.render_widget(Span::styled(note, view.theme.warning()), top);
        }
        let table = Table {
            list: &self.list,
            groups,
            columns: &COLUMNS,
            empty: s.runs.is_empty().then_some(&*empty),
            wraps: false,
        };
        let is_wide = self.is_wide.get();
        table.draw(frame, area, view, |row| {
            let run = row.run;
            // In a wide window the details name the jobs.
            let jobs = if is_wide { String::new() } else { jobs(run) };
            let mark = run_mark(run.state, view.theme);
            vec![
                Span::styled(mark.symbol, mark.style),
                Span::raw(clean(&run.workflow)),
                Span::raw(row.repo.clone()),
                Span::raw(match &row.event {
                    // Behind a long branch, what tells the rows apart would be cut off.
                    Some(event) if !event.is_empty() => format!("{event}  {}", row.place),
                    _ => row.place.clone(),
                }),
                Span::styled(jobs, view.theme.dim()),
                Span::styled(age(view.now, run.at), view.theme.dim()),
            ]
        });
    }
}

fn draw_details(frame: &mut Frame, area: Rect, view: &View, row: &Row) {
    view.hits.add(area, Target::Spot(row.spot()));
    let lines = details::lines(row, view, area);
    frame.render_widget(Paragraph::new(lines), area);
}

/// Cancelled runs are not worth a look, nor are older passes and failures that
/// a newer run has replaced.
fn groups(s: &Snapshot, midnight: Timestamp) -> Vec<Group<Row<'_>>> {
    let repos: BTreeSet<&str> = s.runs.iter().map(|run| run.repo.as_str()).collect();
    let group = |name: &str, empty, belongs: &dyn Fn(&Run) -> bool| {
        let mut runs: Vec<&Run> = s.runs.iter().filter(|run| belongs(run)).collect();
        runs.sort_by_key(|run| std::cmp::Reverse((run.at, run.id)));
        Group {
            name: name.into(),
            note: runs.len().to_string(),
            entries: runs.into_iter().map(|run| row(s, run, &repos)).collect(),
            empty: freshness::or_unread(s, empty),
        }
    };
    let index = RunIndex::new(s);
    // Nobody knows whether a run in a new state of GitHub is over.
    let goes_on = [RunState::Running, RunState::Queued, RunState::Other];
    let is_running = |run: &Run| goes_on.contains(&run.state);
    let mut groups = vec![
        group("Failed", "Nothing failed.", &|run| {
            run.state.has_failed() && !index.is_superseded(run)
        }),
        group("Waiting for approval", "Nothing is waiting.", &|run| {
            let waits = [RunState::WaitingForApproval, RunState::ActionRequired];
            waits.contains(&run.state)
        }),
        group("Running", "Nothing is running.", &is_running),
        group("Passed today", "Nothing passed yet.", &|run| {
            run.state == RunState::Passed && run.at >= midnight
        }),
    ];
    name_events(&mut groups);
    groups
}

/// The same workflow can fail after a push and pass by schedule, and both stay in
/// the list.
fn name_events(groups: &mut [Group<Row>]) {
    let name = |row: &Row| {
        (
            row.run.repo.clone(),
            clean(&row.run.workflow),
            row.place.clone(),
        )
    };
    let mut events: HashMap<_, BTreeSet<String>> = HashMap::new();
    for row in groups.iter().flat_map(|group| &group.entries) {
        let event = run_event(&row.run.event);
        events.entry(name(row)).or_default().insert(event);
    }
    for row in groups.iter_mut().flat_map(|group| &mut group.entries) {
        let is_needed = events.get(&name(row)).is_some_and(|all| all.len() > 1);
        row.event = is_needed.then(|| run_event(&row.run.event));
    }
}

fn row<'a>(s: &'a Snapshot, run: &'a Run, repos: &BTreeSet<&str>) -> Row<'a> {
    let pr = run.pr.as_ref();
    let known = s.prs.iter().find(|known| Some(&known.id) == pr);
    let story = known.and_then(|pr| Some((pr, pr.story.as_ref()?)));
    let story = story.map(|(pr, key)| format!(" {}{}", story_key(key, s), link_mark(pr)));
    let place = match pr {
        Some(id) => format!("#{}{}", id.number, story.unwrap_or_default()),
        None => clean(&run.branch),
    };
    Row {
        run,
        pr: known,
        place,
        event: None,
        repo: short_repo(&run.repo, repos),
        me: s.github_me.as_ref().map(|me| &me.id),
    }
}

/// As short as it can be without being taken for another one.
fn short_repo(repo: &str, all: &BTreeSet<&str>) -> String {
    let name = repo_name(repo);
    let same_name = all.iter().filter(|other| repo_name(other) == name);
    match (all.len(), same_name.count()) {
        (0 | 1, _) => String::new(),
        (_, 1) => clean(name),
        _ => clean(repo),
    }
}

/// The jobs that explain the state of the run.
fn jobs(run: &Run) -> String {
    if run.state == RunState::Passed && run.jobs.is_some() {
        return count(run.known_jobs().len(), "job", "jobs");
    }
    let jobs = run.known_jobs().iter().filter(|job| job.state == run.state);
    let names: Vec<String> = jobs.map(|job| clean(&job.name)).collect();
    if names.is_empty() {
        run_word(run.state).into()
    } else {
        names.join(", ")
    }
}
