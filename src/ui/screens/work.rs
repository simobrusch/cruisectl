//! What needs you, what agents do, and what is next.

use std::collections::{HashMap, HashSet};

use jiff::Timestamp;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::Span;

use super::list::{Entry, ListState};
use super::table::{Column, Group, Table};
use super::words::{age, before_jira, marked_title, not_connected, notice, repo_name, story_key};
use super::{Screen, View};
use crate::domain::{
    Action, ItemRef, Pr, PrId, Run, RunState, Snapshot, Story, StoryKey, WorkItem, WorkList,
    work_list,
};
use crate::ui::Cmd;
use crate::ui::app::Effect;
use crate::ui::hits::{Pane, Spot};
use crate::ui::text::{clean, fit, width};
use crate::ui::theme::Theme;

const COLUMNS: [Column; 4] = [Column::Left, Column::Title, Column::Left, Column::Right];
/// Longer keys of pull requests lose a part of their repo.
const PR_KEY_AT_MOST: usize = 16;
/// With less room than this, a repo says nothing.
const LEAST_REPO: usize = 4;
const NO_SPRINT: &str = "No active sprint. Start one with :sprint start, or open :backlog.";

pub(super) fn screen() -> Box<dyn Screen> {
    Box::new(Work {
        list: ListState::new(),
        notice: None,
    })
}

struct Work {
    list: ListState<ItemRef>,
    notice: Option<String>,
}

#[derive(Clone, Copy)]
enum Kind {
    NeedsYou,
    Agents,
    Waiting,
    ToDo,
}

struct Row {
    item: ItemRef,
    kind: Kind,
    /// The key of the story or the number of the pull request.
    key: String,
    title: String,
    /// The parts of the title of a run.
    run: Option<RunTitle>,
    /// The full name, which the key may shorten.
    repo: String,
    /// Whose story or pull request it is.
    person: String,
    reason: String,
    since: Timestamp,
    /// Whether it is about a review or an answer that somebody was asked for.
    is_asked: bool,
}

impl Entry for Row {
    type Id = ItemRef;

    fn id(&self) -> ItemRef {
        self.item.clone()
    }

    fn spot(&self) -> Spot {
        Spot::Item(self.item.clone())
    }

    fn texts(&self) -> Vec<&str> {
        vec![
            &self.key,
            &self.title,
            &self.repo,
            &self.person,
            &self.reason,
        ]
    }

    fn short_title(&self, columns: usize) -> Option<String> {
        self.run.as_ref().map(|run| run.fit(columns))
    }
}

/// Such as `Deploy production  billing-api v2.14.0`.
struct RunTitle {
    workflow: String,
    repo: String,
    /// What a deployment that waits would put out. Empty for other runs.
    version: String,
}

impl RunTitle {
    fn new(run: &Run) -> Self {
        let is_waiting = run.state == RunState::WaitingForApproval;
        let version = if is_waiting { &run.branch } else { "" };
        Self {
            workflow: clean(&run.workflow),
            repo: clean(repo_name(&run.repo)),
            version: clean(version),
        }
    }

    fn full(&self) -> String {
        let place = [self.repo.as_str(), &self.version].join(" ");
        format!("{}  {}", self.workflow, place.trim())
    }

    /// Nobody should approve a version that they cannot read, so the repo is
    /// cut first, then the workflow.
    fn fit(&self, columns: usize) -> String {
        let version = width(&self.version);
        // The repo comes with two spaces before it and one after it.
        let room = columns.saturating_sub(width(&self.workflow) + 3 + version);
        if room >= LEAST_REPO {
            let repo = fit(&self.repo, room);
            return format!("{}  {repo} {}", self.workflow, self.version);
        }
        let workflow = fit(&self.workflow, columns.saturating_sub(version + 2));
        format!("{workflow}  {}", self.version).trim().to_string()
    }
}

impl Screen for Work {
    fn draw(&self, frame: &mut Frame, area: Rect, view: &View) {
        let groups = groups(view.snapshot, view.work);
        let empty = empty_text(view.snapshot);
        let table = Table {
            list: &self.list,
            groups: &groups,
            columns: &COLUMNS,
            empty: empty.as_deref(),
            wraps: false,
        };
        table.draw(frame, area, view, |row| cells(row, view));
    }

    fn on_cmd(&mut self, cmd: Cmd, snapshot: &Snapshot) -> Vec<Effect> {
        self.update(snapshot);
        let is_done = self.list.on_cmd(cmd);
        self.notice = if is_done {
            None
        } else {
            notice(cmd, self.list.is_filtered())
        };
        Vec::new()
    }

    fn plan(&self, _: Cmd, _: &Snapshot) -> Option<Action> {
        None
    }

    fn available(&self, _: &Snapshot) -> Vec<Cmd> {
        let new = [Cmd::NewStory].into_iter();
        self.list.hints().into_iter().chain(new).collect()
    }

    fn select(&mut self, spot: &Spot, snapshot: &Snapshot) -> bool {
        self.update(snapshot);
        matches!(spot, Spot::Item(item) if self.list.go_to(item))
    }

    fn wheel(&mut self, _: &Pane, lines: isize, _: &Snapshot) {
        self.list.turn_wheel(lines);
    }

    fn set_filter(&mut self, filter: &str) {
        self.list.set_filter(filter);
    }

    fn current(&self, snapshot: &Snapshot) -> Option<ItemRef> {
        self.update(snapshot);
        self.list.current()
    }

    fn says_not_connected(&self, snapshot: &Snapshot) -> bool {
        self.update(snapshot);
        let is_empty = !self.list.is_filtered() && self.list.current().is_none();
        is_empty && not_connected(snapshot, "Jira").is_some()
    }

    fn take_notice(&mut self) -> Option<String> {
        self.notice.take()
    }
}

impl Work {
    fn update(&self, snapshot: &Snapshot) {
        let groups = groups(snapshot, &work_list(snapshot));
        self.list.update(groups.iter().flat_map(|g| &g.entries));
    }
}

/// For finding what the rows are about.
struct Items<'a> {
    snapshot: &'a Snapshot,
    stories: HashMap<&'a StoryKey, &'a Story>,
    prs: HashMap<&'a PrId, &'a Pr>,
    runs: HashMap<u64, &'a Run>,
    /// The reviews and answers that somebody was asked for, and since when.
    asked: HashSet<(ItemRef, Timestamp)>,
}

impl<'a> Items<'a> {
    /// Should an ID come twice, the first one wins.
    fn new(snapshot: &'a Snapshot) -> Self {
        let stories = snapshot.stories.iter().rev().map(|x| (&x.key, x));
        let prs = snapshot.prs.iter().rev().map(|x| (&x.id, x));
        let runs = snapshot.runs.iter().rev().map(|x| (x.id, x));
        Self {
            snapshot,
            stories: stories.collect(),
            prs: prs.collect(),
            runs: runs.collect(),
            asked: snapshot.prs.iter().flat_map(asked).collect(),
        }
    }
}

/// What a pull request waits for, by itself and by its story: a list can show either.
fn asked(pr: &Pr) -> impl Iterator<Item = (ItemRef, Timestamp)> {
    let story = pr.story.clone().map(ItemRef::Story);
    let items: Vec<_> = story
        .into_iter()
        .chain([ItemRef::Pr(pr.id.clone())])
        .collect();
    let waits = pr.waits().into_iter();
    waits.flat_map(move |since| items.clone().into_iter().map(move |item| (item, since)))
}

fn groups(s: &Snapshot, work: &WorkList) -> Vec<Group<Row>> {
    let found = Items::new(s);
    let unknown = before_jira(s);
    let group = |name: &str, items: &[WorkItem], kind, empty| Group {
        name: name.into(),
        note: items.len().to_string(),
        entries: items.iter().map(|item| row(&found, item, kind)).collect(),
        empty: unknown.unwrap_or(empty),
    };
    vec![
        group(
            "Needs you",
            &work.needs_you,
            Kind::NeedsYou,
            "Nothing needs you.",
        ),
        group(
            "Agents working",
            &work.agents_working,
            Kind::Agents,
            "No agent is working.",
        ),
        group(
            "Waiting for others",
            &work.waiting,
            Kind::Waiting,
            "You aren't waiting for anyone.",
        ),
        group("To do", &work.todo, Kind::ToDo, "Nothing left to do."),
    ]
}

fn row(found: &Items, work: &WorkItem, kind: Kind) -> Row {
    let mut row = Row {
        kind,
        key: String::new(),
        title: "(title not loaded)".into(),
        run: None,
        repo: String::new(),
        person: String::new(),
        reason: clean(&work.reason),
        since: work.since,
        is_asked: found.asked.contains(&(work.item.clone(), work.since)),
        item: work.item.clone(),
    };
    match &row.item {
        ItemRef::Story(key) => {
            row.key = story_key(key, found.snapshot);
            if let Some(story) = found.stories.get(key) {
                row.title = marked_title(story, found.snapshot);
                let person = story.assignee.as_ref();
                row.person = person.map(|p| p.name.clone()).unwrap_or_default();
            }
        }
        ItemRef::Pr(id) => {
            row.key = pr_key(id);
            row.repo = id.repo.clone();
            if let Some(pr) = found.prs.get(id) {
                row.title = clean(&pr.title);
                row.person = pr.author.name.clone();
            }
        }
        ItemRef::Run(id) => {
            row.key = "run".into();
            if let Some(run) = found.runs.get(id) {
                let title = RunTitle::new(run);
                row.title = title.full();
                row.run = Some(title);
            }
        }
        ItemRef::Work(id) => {
            let mut works = found.snapshot.works.iter().flatten();
            if let Some(work) = works.find(|work| work.id == *id) {
                row.key = clean(&work.story.0);
                row.title = clean(&format!("{}  {}", work.repo, work.branch));
                row.repo.clone_from(&work.repo);
            }
        }
    }
    row
}

/// The number alone could mean one of several repos. It is never cut.
fn pr_key(id: &PrId) -> String {
    let repo = repo_name(&id.repo);
    let number = format!("#{}", id.number);
    let room = PR_KEY_AT_MOST.saturating_sub(width(&number));
    fit(&clean(repo), room) + &number
}

fn cells(row: &Row, view: &View) -> Vec<Span<'static>> {
    let is_late = row.is_asked && row.since < view.too_long_ago();
    let (mark, waited_style) = if is_late {
        ("!", view.theme.warning())
    } else {
        ("", view.theme.dim())
    };
    let waited = if row.since == Timestamp::MAX {
        String::new()
    } else {
        age(view.now, row.since) + mark
    };
    vec![
        Span::raw(row.key.clone()),
        Span::raw(row.title.clone()),
        Span::styled(row.reason.clone(), style(row.kind, view.theme)),
        Span::styled(waited, waited_style),
    ]
}

fn style(kind: Kind, theme: Theme) -> Style {
    match kind {
        Kind::NeedsYou => theme.warning(),
        Kind::Agents => theme.active(),
        Kind::Waiting | Kind::ToDo => theme.dim(),
    }
}

/// Four empty groups are good news and stay visible, unless a sprint is missing.
fn empty_text(s: &Snapshot) -> Option<String> {
    let has_sprint = !s.board.has_sprints() || s.sprints.iter().any(|sprint| sprint.active);
    let no_sprint = || (!has_sprint).then_some(NO_SPRINT);
    not_connected(s, "Jira").or_else(|| before_jira(s).or_else(no_sprint).map(String::from))
}
