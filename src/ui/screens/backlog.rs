//! Sprints and backlog in rank order, or the board and its backlog if it has no
//! sprints.

mod dragging;
mod rows;

use std::cell::RefCell;

use ratatui::Frame;
use ratatui::layout::Rect;

use super::dragging::{Drags, Held};
use super::list::ListState;
use super::table::{Column, Table};
use super::words::{NO_SPRINTS, before_jira, denied, not_connected, notice};
use super::{Screen, View, Way};
use crate::domain::{
    Action, BoardKind, ItemRef, ON_BOARD, Right, Snapshot, Sprint, StoryKey, is_done,
};
use crate::ui::Cmd;
use crate::ui::app::Effect;
use crate::ui::hits::{Pane, Spot};
use dragging::Shown;
pub(in crate::ui) use rows::id_if_needed;
use rows::{cells, groups, section_of};

const COLUMNS: [Column; 5] = [
    Column::Left,
    Column::Title,
    Column::Left,
    Column::Left,
    Column::Right,
];
const NO_STORIES: &str = "No stories yet. Write the first one with :new.";
const HAS_NO_BACKLOG: &str = "This board has no sprints and no backlog.";
const IS_UNCLEAR: &str = "Jira didn't say yet whether this board has a backlog. Try again later.";
const HAS_NO_COLUMN: &str = "This board has no column for that. Look at its settings in Jira.";
/// Jira's backlog has only stories that are still to do.
const IS_FINISHED: &str = "Finished stories stay on the board.";
const ONE_BY_ONE: &str = "On this board, stories go one at a time.";
const NO_SPRINT: &str = "No active sprint. Start one with :sprint start.";
const USE_TOGGLE: &str = "This board has no sprints. Use {toggle_sprint} for its backlog.";
const NO_OTHER: &str = "There is no other sprint. Create one with :sprint create.";

pub(super) fn screen() -> Box<dyn Screen> {
    Box::new(Backlog {
        list: ListState::new(),
        sent: RefCell::new(None),
        held: RefCell::new(None),
        shown: RefCell::default(),
        notice: None,
    })
}

struct Backlog {
    list: ListState<StoryKey>,
    /// The selected stories that were sent to a sprint or to the board, until
    /// they get there.
    sent: RefCell<Option<Sent>>,
    /// The story that the mouse holds.
    held: RefCell<Option<Held>>,
    shown: RefCell<Shown>,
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
        let shown = table.draw(frame, area, view, |row| cells(row, view.theme));
        self.shown.replace(Shown::new(shown, s));
        self.mark_target(frame, view);
    }

    fn forget_items(&mut self) {
        self.list.clear_selection();
        *self.sent.get_mut() = None;
    }

    fn on_cmd(&mut self, cmd: Cmd, snapshot: &Snapshot) -> Vec<Effect> {
        self.update(snapshot);
        let selected = self.list.selected();
        let is_done = self.list.on_cmd(cmd);
        if cmd == Cmd::Select && takes_several(snapshot) {
            self.list.toggle_select();
        }
        if self.list.selected() != selected {
            // From here on the selection is for something else.
            *self.sent.get_mut() = None;
        }
        if is_done {
            return Vec::new();
        }
        let action = self.plan(cmd, snapshot);
        match &action {
            Some(action) if cmd == Cmd::ToggleSprint => {
                *self.sent.get_mut() = self.sent(action, snapshot);
            }
            Some(_) => {}
            None => self.notice = self.why_not(cmd, snapshot),
        }
        action.map(Effect::act).into_iter().collect()
    }

    fn plan(&self, cmd: Cmd, snapshot: &Snapshot) -> Option<Action> {
        self.update(snapshot);
        if self.refused(cmd, snapshot).is_some() {
            return None;
        }
        match cmd {
            Cmd::RankDown => self.rank_down(snapshot),
            Cmd::RankUp => self.rank_up(snapshot),
            Cmd::ToggleSprint => self.toggle_sprint(snapshot),
            _ => None,
        }
    }

    fn selected(&self, snapshot: &Snapshot) -> Vec<StoryKey> {
        self.update(snapshot);
        self.list.selected()
    }

    fn available(&self, snapshot: &Snapshot) -> Vec<Cmd> {
        self.update(snapshot);
        let has_story = self.list.current().is_some();
        let changes = [Cmd::ToggleSprint, Cmd::RankDown, Cmd::RankUp].into_iter();
        let changes = changes.filter(|cmd| self.plan(*cmd, snapshot).is_some());
        let to_sprint = (!self.ways(snapshot).is_empty()).then_some(Cmd::ToSprint);
        let select = (has_story && takes_several(snapshot)).then_some(Cmd::Select);
        let edit = has_story.then_some(Cmd::Edit);
        let sprints = snapshot.can_change_sprints().then_some(Cmd::Sprints);
        let new = [Cmd::NewStory].into_iter().chain(edit).chain(sprints);
        let cmds = changes
            .chain(to_sprint)
            .chain(select)
            .chain(self.list.hints());
        cmds.chain(new).collect()
    }

    fn select(&mut self, spot: &Spot, snapshot: &Snapshot) -> bool {
        self.update(snapshot);
        matches!(spot, Spot::Item(ItemRef::Story(key)) if self.list.go_to(key))
    }

    fn wheel(&mut self, _: &Pane, lines: isize, _: &Snapshot) {
        self.list.turn_wheel(lines);
    }

    fn set_filter(&mut self, filter: &str) {
        self.list.set_filter(filter);
    }

    fn current(&self, snapshot: &Snapshot) -> Option<ItemRef> {
        self.update(snapshot);
        self.list.current().map(ItemRef::Story)
    }

    fn ways(&self, snapshot: &Snapshot) -> Vec<Way> {
        self.update(snapshot);
        self.ways_out(snapshot)
    }

    fn drags(&self) -> Option<&dyn Drags> {
        Some(self)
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
            Cmd::ToggleSprint | Cmd::ToSprint => denied_plan(s, &self.targets()),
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
    /// all of them are in it. Without sprints, the board stands for it.
    fn toggle_sprint(&self, s: &Snapshot) -> Option<Action> {
        let target = match s.board {
            BoardKind::Sprints => active_sprint(s)?.id,
            BoardKind::ColumnsAndBacklog => ON_BOARD,
            BoardKind::BacklogColumn => return self.toggle_backlog_column(s),
            BoardKind::Columns | BoardKind::Unclear => return None,
        };
        let keys = self.targets();
        if keys.is_empty() {
            return None;
        }
        let mut stories = s.stories.iter().filter(|x| keys.contains(&x.key));
        let mut there = stories.clone();
        let all_in = stories.all(|story| story.sprint == Some(target));
        // Of several, the others can still go.
        if all_in && target == ON_BOARD && there.all(|story| is_done(s, story)) {
            return None;
        }
        let sprint = (!all_in).then_some(target);
        Some(Action::SetSprint { keys, sprint })
    }

    /// Moves the current story into the first column of the board, or into the
    /// one that is the backlog.
    fn toggle_backlog_column(&self, s: &Snapshot) -> Option<Action> {
        let key = self.list.current()?;
        let story = s.stories.iter().find(|story| story.key == key)?;
        let to = if s.is_in_backlog(story) {
            s.first_column()
        } else {
            s.backlog_column()
        };
        let status = s.columns.get(to?)?.statuses.first()?;
        Some(Action::move_story(key, status.clone()))
    }

    /// What to wait for after this action, if it is for the selection.
    fn sent(&self, action: &Action, s: &Snapshot) -> Option<Sent> {
        let Action::SetSprint { keys, sprint } = action else {
            return None;
        };
        (!self.list.selected().is_empty()).then(|| Sent {
            keys: keys.clone(),
            sprint: *sprint,
            were_pending: s.pending.clone(),
        })
    }

    /// What to say about a command that sends nothing.
    fn why_not(&self, cmd: Cmd, s: &Snapshot) -> Option<String> {
        let has_target = match cmd {
            Cmd::ToggleSprint | Cmd::ToSprint => self.has_target(),
            Cmd::Select | Cmd::RankDown | Cmd::RankUp => self.list.current().is_some(),
            _ => true,
        };
        if !has_target {
            return Some("There is no story here.".into());
        }
        let text = match cmd {
            Cmd::Select if takes_several(s) => return None,
            Cmd::Select => ONE_BY_ONE,
            Cmd::RankDown => "Already last.",
            Cmd::RankUp => "Already first.",
            Cmd::ToggleSprint => match s.board {
                BoardKind::Sprints => NO_SPRINT,
                BoardKind::Unclear => IS_UNCLEAR,
                BoardKind::BacklogColumn => HAS_NO_COLUMN,
                BoardKind::ColumnsAndBacklog => IS_FINISHED,
                BoardKind::Columns => HAS_NO_BACKLOG,
            },
            Cmd::ToSprint if s.board.has_sprints() => NO_OTHER,
            Cmd::ToSprint if s.board.has_backlog() => USE_TOGGLE,
            Cmd::ToSprint => return Some(NO_SPRINTS.into()),
            _ => return notice(cmd, self.list.is_filtered()),
        };
        self.refused(cmd, s).or_else(|| Some(text.into()))
    }
}

/// Why Jira would not let these go to another sprint, or onto the board and off it.
fn denied_plan(s: &Snapshot, stories: &[StoryKey]) -> Option<String> {
    let is_move = s.board == BoardKind::BacklogColumn;
    let right = if is_move { Right::Move } else { Right::Plan };
    denied(s, right, stories)
}

/// Whether several stories can go to a sprint or to the board together. A new
/// status is for one story, because Jira can have a question about it.
fn takes_several(s: &Snapshot) -> bool {
    matches!(s.board, BoardKind::Sprints | BoardKind::ColumnsAndBacklog)
}

fn active_sprint(s: &Snapshot) -> Option<&Sprint> {
    s.sprints.iter().find(|sprint| sprint.active)
}
