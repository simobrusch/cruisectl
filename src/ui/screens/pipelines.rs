//! GitHub Actions runs, with the jobs and log lines of the one under the cursor.

mod details;

use std::cell::Cell;

use jiff::Timestamp;
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::text::Span;
use ratatui::widgets::{Block, Borders, Padding, Paragraph};

use super::list::{Entry, ListState};
use super::looks::failure_of;
use super::table::{Column, Group, Table, draw_footer};
use super::words::{
    LOADING, TO_THE_LEFT, TO_THE_RIGHT, age, count, link_mark, not_connected, notice, run_mark,
    run_word, story_key,
};
use super::{Screen, View};
use crate::domain::{Action, ItemRef, Pr, Run, RunIndex, RunState, Snapshot, Subject};
use crate::ui::Cmd;
use crate::ui::app::Effect;
use crate::ui::hits::{Pane, Spot, Target};
use crate::ui::text::clean;

/// From this window width on, the details are beside the list.
const WIDE: u16 = 100;
const LIST_AT_MOST: u16 = 64;
const COLUMNS: [Column; 5] = [
    Column::Left,
    Column::Title,
    Column::Left,
    Column::Left,
    Column::Right,
];
const NO_RUNS: &str = "No pipeline runs yet. Runs of GitHub Actions show up here.";
const UNREAD: &str = "The pipeline runs of GitHub aren't read yet.";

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
        all.map(String::as_str).collect()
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
                let list = Constraint::Length(LIST_AT_MOST.min(area.width * 9 / 20));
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
        let empty = empty_text(view.snapshot);
        let table = Table {
            list: &self.list,
            groups,
            columns: &COLUMNS,
            empty: Some(&empty),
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
                Span::raw(row.place.clone()),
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

/// The snapshot does not say whether GitHub has answered, only whether Jira has
/// and since when a repo is known. So "Loading" is certain only at the start.
fn empty_text(s: &Snapshot) -> String {
    let is_starting = s.synced_at.is_none() && !s.has_trouble() && s.prs.is_empty();
    let is_unread = s.repos.iter().any(|repo| repo.synced_at.is_none());
    let otherwise = match (is_starting, is_unread) {
        (true, _) => LOADING,
        (false, true) => UNREAD,
        (false, false) => NO_RUNS,
    };
    not_connected(s, "GitHub").unwrap_or_else(|| otherwise.into())
}

/// Cancelled runs are not worth a look, nor are older passes and failures that
/// a newer run has replaced.
fn groups(s: &Snapshot, midnight: Timestamp) -> Vec<Group<Row<'_>>> {
    let group = |name: &str, empty, belongs: &dyn Fn(&Run) -> bool| {
        let mut runs: Vec<&Run> = s.runs.iter().filter(|run| belongs(run)).collect();
        runs.sort_by_key(|run| std::cmp::Reverse((run.at, run.id)));
        Group {
            name: name.into(),
            note: runs.len().to_string(),
            entries: runs.into_iter().map(|run| row(s, run)).collect(),
            empty,
        }
    };
    let index = RunIndex::new(s);
    let is_running = |run: &Run| matches!(run.state, RunState::Running | RunState::Queued);
    vec![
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
    ]
}

fn row<'a>(s: &'a Snapshot, run: &'a Run) -> Row<'a> {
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
