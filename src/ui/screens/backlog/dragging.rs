//! A story that is dropped on another one gets its place, and on the name of a
//! sprint it goes there. Each drop is one change, so that one undo takes it back.

use ratatui::Frame;
use ratatui::layout::Rect;

use super::rows::{List, groups, label, list_of, lists, section_of, shares_list};
use super::{Backlog, HAS_NO_BACKLOG, HAS_NO_COLUMN, IS_FINISHED, IS_UNCLEAR, denied_plan};
use crate::domain::sprint_name::called_in_a_row;
use crate::domain::{Action, BoardKind, ItemRef, ON_BOARD, Right, Snapshot, StoryKey, is_done};
use crate::ui::hits::{Hits, Spot, Target};
use crate::ui::screens::dragging::{Drags, Held, Landing, mark_end};
use crate::ui::screens::table;
use crate::ui::screens::words::denied;
use crate::ui::screens::{View, Way};
use crate::ui::text::clean;

const NOWHERE: &str = "Drop it on another story or on the name of a list. Esc cancels.";
const HAS_NO_NAME: &str = "Jira didn't name this sprint. Move the story in Jira.";

/// What the last frame showed, as far as it matters for a drop.
#[derive(Default)]
pub(super) struct Shown {
    rows: Rect,
    is_cut: (bool, bool),
    /// The names of the lists, and the lines of the empty ones.
    lists: Vec<(Rect, List)>,
}

impl Shown {
    pub fn new(shown: table::Shown, s: &Snapshot) -> Self {
        let lists = lists(s);
        let places = shown.groups.into_iter();
        Self {
            rows: shown.rows,
            is_cut: shown.is_cut,
            lists: places
                .filter_map(|(row, index)| Some((row, *lists.get(index)?)))
                .collect(),
        }
    }
}

/// What lies under the pointer.
enum Place {
    List(Rect, List),
    Story(StoryKey),
}

impl Drags for Backlog {
    fn hold(&self, held: Option<Held>) {
        self.held.replace(held);
    }

    fn has(&self, key: &StoryKey, s: &Snapshot) -> bool {
        let groups = groups(s);
        let mut rows = groups.iter().flat_map(|group| &group.entries);
        rows.any(|row| row.story.key == *key && self.list.matches(row))
    }

    fn landing(&self, held: &Held, hits: &Hits, s: &Snapshot) -> Landing {
        self.update(s);
        match self.place_at(held, hits) {
            Some(Place::List(_, list)) => self.to_list(&held.key, list, s),
            Some(Place::Story(key)) => self.beside(&held.key, &key, s),
            None => Landing::Nothing(NOWHERE.into()),
        }
    }

    fn on_drop(&self, action: &Action, s: &Snapshot) {
        let selected = self.list.selected();
        if matches!(action, Action::SetSprint { keys, .. } if *keys == selected) {
            self.sent.replace(self.sent(action, s));
        }
    }

    fn pull(&self, held: &Held) -> isize {
        let shown = self.shown.borrow();
        match shown.is_cut {
            (true, _) if held.at.y <= shown.rows.y => -1,
            (_, true) if held.at.y + 1 >= shown.rows.bottom() => 1,
            _ => 0,
        }
    }
}

impl Backlog {
    /// Call this once everything else is drawn.
    pub(super) fn mark_target(&self, frame: &mut Frame, view: &View) {
        let held = self.held.borrow();
        let Some(held) = held.as_ref() else {
            return;
        };
        let landing = self.landing(held, view.hits, view.snapshot);
        let Some((goes, place)) = landing.mark().zip(self.place_at(held, view.hits)) else {
            return;
        };
        let onto = match place {
            Place::List(row, _) => return mark_end(frame, row, goes, view.theme),
            Place::Story(key) => key,
        };
        let (sign, style) = match landing {
            Landing::Sends(Action::Rank { before, .. }, _) if before.as_ref() == Some(&onto) => {
                ("↑", view.theme.key())
            }
            Landing::Sends(..) => ("↓", view.theme.key()),
            _ => ("✗", view.theme.warning()),
        };
        let row = Rect {
            y: held.at.y,
            height: 1,
            ..self.shown.borrow().rows
        };
        frame.buffer_mut().set_style(row, style);
        frame.buffer_mut()[(row.x, row.y)].set_symbol(sign);
    }

    fn place_at(&self, held: &Held, hits: &Hits) -> Option<Place> {
        let shown = self.shown.borrow();
        let mut lists = shown.lists.iter();
        if let Some((row, list)) = lists.find(|(row, _)| row.contains(held.at)) {
            return Some(Place::List(*row, *list));
        }
        match hits.at(held.at)?.target {
            Target::Spot(Spot::Item(ItemRef::Story(key))) => Some(Place::Story(key)),
            _ => None,
        }
    }

    /// All selected stories go together, but one beside them goes alone.
    fn taken_along(&self, held: &StoryKey) -> Vec<StoryKey> {
        let selected = self.list.selected();
        if selected.contains(held) {
            selected
        } else {
            vec![held.clone()]
        }
    }

    fn to_list(&self, held: &StoryKey, list: List, s: &Snapshot) -> Landing {
        let who = Who::of(&self.taken_along(held));
        match change_of_list(held, self.taken_along(held), list, s) {
            Ok(action) => {
                let (goes, name) = (who.verb("goes", "go"), name_of(list, s));
                Landing::Sends(action, format!("{} {goes} to {name}.", who.name))
            }
            Err(landing) => landing,
        }
    }

    /// The same changes for the keyboard: where the chosen stories can go.
    pub(super) fn ways_out(&self, s: &Snapshot) -> Vec<Way> {
        let keys = self.targets();
        let Some(first) = keys.first().filter(|_| s.board.has_sprints()) else {
            return Vec::new();
        };
        let way = |(list, group)| {
            Some(Way {
                label: label(group),
                name: name_of(list, s),
                action: change_of_list(first, keys.clone(), list, s).ok()?,
            })
        };
        let groups = groups(s);
        let lists = lists(s).into_iter().zip(&groups);
        lists.filter_map(way).collect()
    }

    /// From above it goes behind the other story, and from below before it, so
    /// that every place of the list can be reached.
    fn beside(&self, held: &StoryKey, onto: &StoryKey, s: &Snapshot) -> Landing {
        let find = |key: &StoryKey| s.stories.iter().find(|story| story.key == *key);
        let nowhere = || Landing::Nothing(NOWHERE.into());
        let (Some(story), Some(other)) = (find(held), find(onto)) else {
            return nowhere();
        };
        if held == onto {
            return nowhere();
        }
        if !shares_list(s, story, other) {
            // This would be two changes: another list and a place in it.
            let list = list_of(s, other);
            let change = change_of_list(held, self.taken_along(held), list, s);
            let who = Who::of(&self.taken_along(held)).name;
            let name = name_of(list, s);
            let text = format!("Drop it on the list's name to move {who} to {name}.");
            return change.err().unwrap_or(Landing::Refused(text));
        }
        if let Some(why) = denied(s, Right::Rank, std::slice::from_ref(held)) {
            return Landing::Refused(why);
        }
        let section = section_of(s, held).unwrap_or_default();
        let index = |key: &StoryKey| section.iter().position(|row| row.story.key == *key);
        let Some(from) = index(held) else {
            return nowhere();
        };
        let who = clean(&held.0);
        let (before, text) = match index(onto) {
            // One that Jira doesn't have yet comes after all others.
            None if from + 1 == section.len() => {
                return Landing::Nothing(format!("{who} is last already."));
            }
            None => (None, format!("{who} goes to the end of the list.")),
            Some(to) if to < from => {
                let text = format!("{who} goes before {}.", clean(&onto.0));
                (Some(onto.clone()), text)
            }
            Some(to) => {
                let next = section.get(to + 1).map(|row| row.story.key.clone());
                (next, format!("{who} goes behind {}.", clean(&onto.0)))
            }
        };
        let key = held.clone();
        Landing::Sends(Action::Rank { key, before }, text)
    }
}

/// The change, or why there is none.
fn change_of_list(
    held: &StoryKey,
    keys: Vec<StoryKey>,
    list: List,
    s: &Snapshot,
) -> Result<Action, Landing> {
    let refused = |why: &str| Err(Landing::Refused(why.into()));
    if let Some(why) = denied_plan(s, &keys) {
        return refused(&why);
    }
    let sprint = match list {
        List::Unknown => return refused(HAS_NO_NAME),
        List::All if s.board == BoardKind::Unclear => return refused(IS_UNCLEAR),
        List::All => return refused(HAS_NO_BACKLOG),
        List::Sprint(id) => Some(id),
        List::Board => Some(ON_BOARD),
        List::Backlog => None,
    };
    let moving = || s.stories.iter().filter(|story| keys.contains(&story.key));
    if moving().all(|story| list_of(s, story) == list) {
        let who = Who::of(&keys);
        let (is, name) = (who.verb("is", "are"), name_of(list, s));
        let text = format!("{} {is} in {name} already.", who.name);
        return Err(Landing::Nothing(text));
    }
    if s.board == BoardKind::BacklogColumn {
        let column = match list {
            List::Backlog => s.backlog_column(),
            _ => s.first_column(),
        };
        let status = column.and_then(|at| s.columns.get(at)?.statuses.first());
        return match status {
            Some(status) => Ok(Action::move_story(held.clone(), status.clone())),
            None => refused(HAS_NO_COLUMN),
        };
    }
    let is_finished = || moving().all(|story| is_done(s, story));
    if s.board == BoardKind::ColumnsAndBacklog && list == List::Backlog && is_finished() {
        return refused(IS_FINISHED);
    }
    Ok(Action::SetSprint { keys, sprint })
}

/// The stories that a drop moves, for a sentence.
struct Who {
    name: String,
    is_one: bool,
}

impl Who {
    fn of(keys: &[StoryKey]) -> Self {
        let (name, is_one) = match keys {
            [key] => (clean(&key.0), true),
            keys => (format!("{} stories", keys.len()), false),
        };
        Self { name, is_one }
    }

    fn verb(&self, one: &'static str, several: &'static str) -> &'static str {
        if self.is_one { one } else { several }
    }
}

fn name_of(list: List, s: &Snapshot) -> String {
    match list {
        List::Sprint(id) => {
            let sprint = s.sprints.iter().find(|sprint| sprint.id == id);
            sprint.map_or("the sprint".into(), |sprint| {
                called_in_a_row(&s.sprints, id, &sprint.name)
            })
        }
        List::Backlog => "the backlog".into(),
        List::Board | List::All => "the board".into(),
        List::Unknown => "another sprint".into(),
    }
}
