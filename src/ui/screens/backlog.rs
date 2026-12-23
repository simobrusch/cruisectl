//! Sprints and backlog in rank order, or the whole board if it has no sprints.

use std::cell::RefCell;

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::text::Span;

use super::list::{Entry, ListState};
use super::table::{Column, Group, Table};
use super::words::{before_jira, count, denied, not_connected, notice, story_key, story_title};
use super::{Screen, View};
use crate::domain::{
    Action, BoardKind, ItemRef, Readiness, Right, Snapshot, Sprint, Story, StoryKey, is_unstarted,
};
use crate::ui::Cmd;
use crate::ui::app::Effect;
use crate::ui::text::clean;
use crate::ui::theme::Theme;

const COLUMNS: [Column; 5] = [
    Column::Left,
    Column::Title,
    Column::Left,
    Column::Left,
    Column::Right,
];
const NO_STORIES: &str = "No stories yet. Create the first one in Jira.";
const HAS_NO_SPRINTS: &str = "This board has no sprints.";
const NO_SPRINT: &str = "No active sprint. Start one in Jira first.";

pub(super) fn screen() -> Box<dyn Screen> {
    Box::new(Backlog {
        list: ListState::new(),
        sent: RefCell::new(None),
        notice: None,
    })
}

struct Backlog {
    list: ListState<StoryKey>,
    /// The selected stories that were sent to a sprint, until they get there.
    sent: RefCell<Option<Sent>>,
    notice: Option<String>,
}

struct Sent {
    keys: Vec<StoryKey>,
    sprint: Option<u64>,
    /// Those that had another change on its way already.
    were_pending: Vec<StoryKey>,
}

impl Sent {
    fn has_begun(&self, s: &Snapshot) -> bool {
        self.keys.iter().all(|key| {
            let is_new = !self.were_pending.contains(key);
            let story = s.stories.iter().find(|story| story.key == *key);
            // A story that is gone has nothing left to wait for.
            (is_new && s.pending.contains(key))
                || story.is_none_or(|story| story.sprint == self.sprint)
        })
    }
}

struct Row<'a> {
    story: &'a Story,
    /// The key with a mark while a change is on its way.
    key: String,
    /// The readiness of an unstarted story, otherwise its column.
    state: String,
}

impl Entry for Row<'_> {
    type Id = StoryKey;

    fn id(&self) -> StoryKey {
        self.story.key.clone()
    }

    fn texts(&self) -> Vec<&str> {
        let person = self.story.assignee.as_ref().map(|p| p.name.as_str());
        let texts = [&self.key, &self.story.title, &self.state];
        texts
            .map(String::as_str)
            .into_iter()
            .chain(person)
            .collect()
    }
}

impl Screen for Backlog {
    fn draw(&self, frame: &mut Frame, area: Rect, view: &View) {
        let s = view.snapshot;
        self.settle(s);
        let empty = not_connected(s, "Jira");
        let empty = empty.unwrap_or_else(|| before_jira(s).unwrap_or(NO_STORIES).into());
        let table = Table {
            list: &self.list,
            groups: &groups(s),
            columns: &COLUMNS,
            empty: Some(&empty),
            wraps: false,
        };
        table.draw(frame, area, view.theme, |row| cells(row, view.theme));
    }

    fn forget_items(&mut self) {
        self.list.clear_selection();
        *self.sent.get_mut() = None;
    }

    fn on_cmd(&mut self, cmd: Cmd, snapshot: &Snapshot) -> Vec<Effect> {
        self.update(snapshot);
        let selected = self.list.selected();
        let is_done = self.list.on_cmd(cmd);
        if cmd == Cmd::Select {
            self.list.toggle_select();
        }
        if self.list.selected() != selected {
            // From here on the selection is for something else.
            *self.sent.get_mut() = None;
        }
        if is_done {
            return Vec::new();
        }
        let has_target = match cmd {
            Cmd::ToggleSprint => self.has_target(),
            Cmd::Select | Cmd::RankDown | Cmd::RankUp => self.list.current().is_some(),
            _ => true,
        };
        if !has_target {
            self.notice = Some("There is no story here.".into());
            return Vec::new();
        }
        let refused = self.refused(cmd, snapshot);
        let action = match cmd {
            _ if refused.is_some() => {
                self.notice = refused;
                None
            }
            Cmd::Select => None,
            Cmd::RankDown => self.rank_down(snapshot).or_else(|| {
                self.notice = Some("Already last.".into());
                None
            }),
            Cmd::RankUp => self.rank_up(snapshot).or_else(|| {
                self.notice = Some("Already first.".into());
                None
            }),
            Cmd::ToggleSprint => self.toggle_sprint(snapshot),
            _ => {
                self.notice = notice(cmd, self.list.is_filtered());
                None
            }
        };
        action.map(Effect::act).into_iter().collect()
    }

    fn available(&self, snapshot: &Snapshot) -> Vec<Cmd> {
        self.update(snapshot);
        let has_story = self.list.current().is_some();
        let own = [
            (
                Cmd::ToggleSprint,
                self.has_target() && active_sprint(snapshot).is_some(),
            ),
            (Cmd::RankDown, self.rank_down(snapshot).is_some()),
            (Cmd::RankUp, self.rank_up(snapshot).is_some()),
            // Only sprints take several at once.
            (Cmd::Select, has_story && snapshot.board.has_sprints()),
        ];
        let own = own
            .into_iter()
            .filter(|(cmd, works)| *works && self.refused(*cmd, snapshot).is_none());
        own.map(|(cmd, _)| cmd).chain(self.list.hints()).collect()
    }

    fn set_filter(&mut self, filter: &str) {
        self.list.set_filter(filter);
    }

    fn current(&self, snapshot: &Snapshot) -> Option<ItemRef> {
        self.update(snapshot);
        self.list.current().map(ItemRef::Story)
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

impl Backlog {
    fn update(&self, snapshot: &Snapshot) {
        self.settle(snapshot);
        let groups = groups(snapshot);
        self.list.update(groups.iter().flat_map(|g| &g.entries));
    }

    /// Ends the selection of stories that are on their way. Until then the
    /// change may still be refused, and nobody wants to select them again.
    fn settle(&self, s: &Snapshot) {
        let mut sent = self.sent.borrow_mut();
        if let Some(begun) = sent.take_if(|sent| sent.has_begun(s)) {
            self.list.deselect(&begun.keys);
        }
    }

    fn has_target(&self) -> bool {
        !self.targets().is_empty()
    }

    /// The stories that a command changes: the selected ones or the current one.
    fn targets(&self) -> Vec<StoryKey> {
        let selected = self.list.selected();
        if selected.is_empty() {
            self.list.current().into_iter().collect()
        } else {
            selected
        }
    }

    /// Why Jira would not let the user do this.
    fn refused(&self, cmd: Cmd, s: &Snapshot) -> Option<String> {
        match cmd {
            Cmd::ToggleSprint => denied(s, Right::Plan, &self.targets()),
            Cmd::RankDown | Cmd::RankUp => denied(s, Right::Rank, self.list.current().as_slice()),
            _ => None,
        }
    }

    /// Behind the next story that the filter shows.
    fn rank_down(&self, s: &Snapshot) -> Option<Action> {
        let key = self.list.current()?;
        let section = section_of(s, &key)?;
        let mut rest = section
            .iter()
            .skip_while(|row| row.story.key != key)
            .skip(1);
        rest.find(|row| self.list.matches(*row))?;
        let before = rest.next().map(|row| row.story.key.clone());
        Some(Action::Rank { key, before })
    }

    /// Before the story above that the filter shows.
    fn rank_up(&self, s: &Snapshot) -> Option<Action> {
        let key = self.list.current()?;
        let section = section_of(s, &key)?;
        let above = section.iter().take_while(|row| row.story.key != key);
        let above = above.filter(|row| self.list.matches(*row)).last()?;
        let before = Some(above.story.key.clone());
        Some(Action::Rank { key, before })
    }

    /// Puts the selected stories into the active sprint, or takes them out if
    /// all of them are in it.
    fn toggle_sprint(&mut self, s: &Snapshot) -> Option<Action> {
        let has_selection = !self.list.selected().is_empty();
        let keys = self.targets();
        let Some(active) = active_sprint(s) else {
            let has_sprints = s.board.has_sprints();
            let why = if has_sprints {
                NO_SPRINT
            } else {
                HAS_NO_SPRINTS
            };
            self.notice = Some(why.into());
            return None;
        };
        let mut stories = s.stories.iter().filter(|x| keys.contains(&x.key));
        let all_in = stories.all(|story| story.sprint == Some(active.id));
        let sprint = (!all_in).then_some(active.id);
        *self.sent.get_mut() = has_selection.then(|| Sent {
            keys: keys.clone(),
            sprint,
            were_pending: s.pending.clone(),
        });
        Some(Action::SetSprint { keys, sprint })
    }
}

fn active_sprint(s: &Snapshot) -> Option<&Sprint> {
    s.sprints.iter().find(|sprint| sprint.active)
}

/// The rows of the sprint or backlog that the story is in.
fn section_of<'a>(s: &'a Snapshot, key: &StoryKey) -> Option<Vec<Row<'a>>> {
    let story = s.stories.iter().find(|story| story.key == *key)?;
    Some(rows(s, |other| other.sprint == story.sprint))
}

/// The active sprints, the future ones, and the stories without a sprint. No
/// story is left out: those of a sprint that Jira did not name come last.
fn groups(s: &Snapshot) -> Vec<Group<Row<'_>>> {
    let (active, future): (Vec<_>, Vec<_>) = s.sprints.iter().partition(|sprint| sprint.active);
    let sprints = active.into_iter().chain(future);
    let sprints = sprints.map(|sprint| {
        let rows = rows(s, |story| story.sprint == Some(sprint.id));
        let active = if sprint.active { "active, " } else { "" };
        Group {
            name: clean(&sprint.name),
            note: active.to_string() + &total(&rows),
            entries: rows,
            empty: "No stories in this sprint.",
        }
    });
    let rest = rows(s, |story| story.sprint.is_none());
    let name = match s.board {
        BoardKind::Sprints => "Backlog",
        BoardKind::Columns => "All stories",
        BoardKind::ColumnsAndBacklog => "Board and backlog",
    };
    let backlog = Group {
        name: name.into(),
        note: total(&rest),
        entries: rest,
        empty: if s.board.has_sprints() {
            "No stories in the backlog."
        } else {
            "No stories."
        },
    };
    let is_known = |id| s.sprints.iter().any(|sprint| sprint.id == id);
    let others = rows(s, |story| story.sprint.is_some_and(|id| !is_known(id)));
    let others = (!others.is_empty()).then(|| Group {
        name: "Other sprints".into(),
        note: total(&others),
        entries: others,
        empty: "",
    });
    sprints.chain([backlog]).chain(others).collect()
}

fn rows(s: &Snapshot, belongs: impl Fn(&Story) -> bool) -> Vec<Row<'_>> {
    let stories = s.stories.iter().filter(|story| belongs(story));
    let mut stories: Vec<&Story> = stories.collect();
    stories.sort_by_key(|story| (story.sprint, story.rank, &story.key));
    let row = |story| Row {
        story,
        key: story_key(&story.key, s),
        state: state(s, story),
    };
    stories.into_iter().map(row).collect()
}

fn state(s: &Snapshot, story: &Story) -> String {
    let is_unstarted = is_unstarted(s, story);
    let text = match story.readiness {
        Readiness::Ready if is_unstarted => "ready",
        Readiness::Unclear(_) if is_unstarted => "unclear",
        Readiness::TooBig(_) if is_unstarted => "too big",
        _ => &story.status.name,
    };
    clean(text)
}

/// Such as `3 stories, 8 points, 1 without an estimate`. Sub-tasks are left out,
/// because the story carries the estimate.
fn total(rows: &[Row]) -> String {
    let stories = rows.iter().map(|row| row.story);
    let stories: Vec<&Story> = stories.filter(|x| x.sub_task_of.is_none()).collect();
    let number_of = count(stories.len(), "story", "stories");
    let points: f32 = stories.iter().filter_map(|story| story.points).sum();
    #[expect(clippy::float_cmp, reason = "only exactly one is singular")]
    let word = if points == 1.0 { "point" } else { "points" };
    let total = format!("{number_of}, {} {word}", number(points));
    let open = stories.iter().filter(|x| x.points.is_none()).count();
    if open == 0 {
        return total;
    }
    format!("{total}, {open} without an estimate")
}

/// Such as `3 pts`. The spaces keep the numbers below each other.
fn points(story: &Story) -> String {
    match story.points.map(number) {
        Some(1.0) => "1 pt ".into(),
        Some(points) => format!("{points} pts"),
        None => "–    ".into(),
    }
}

/// Without the small errors of adding fractions.
fn number(points: f32) -> f32 {
    (points * 100.0).round() / 100.0
}

fn cells(row: &Row, theme: Theme) -> Vec<Span<'static>> {
    let story = row.story;
    let person = story.assignee.as_ref().map(|p| clean(&p.name));
    let state = match story.readiness {
        Readiness::Unclear(_) | Readiness::TooBig(_) if row.state != clean(&story.status.name) => {
            theme.warning()
        }
        _ => theme.dim(),
    };
    vec![
        Span::raw(row.key.clone()),
        Span::raw(story_title(story)),
        Span::raw(person.unwrap_or_default()),
        Span::styled(row.state.clone(), state),
        Span::raw(points(story)),
    ]
}
