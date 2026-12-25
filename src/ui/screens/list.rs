//! The cursor, the filter and the selection of a list.

use std::cell::{Cell, RefCell};
use std::ops::Range;

use crate::ui::Cmd;
use crate::ui::hits::Spot;
use crate::ui::text::clean;

/// Something that a list shows in a row of its own.
pub trait Entry {
    type Id: Clone + PartialEq;

    fn id(&self) -> Self::Id;

    /// What a click on its row selects.
    fn spot(&self) -> Spot;

    /// What the filter looks through.
    fn texts(&self) -> Vec<&str>;

    /// Whether the filter finds it. `wanted` is in lowercase and not empty.
    fn matches(&self, wanted: &str) -> bool {
        let mut texts = self.texts().into_iter();
        texts.any(|text| clean(text).to_lowercase().contains(wanted))
    }

    /// The title in at most `columns`, if it is not simply cut at its end.
    fn short_title(&self, _columns: usize) -> Option<String> {
        None
    }
}

/// Where the user is in a list. It holds IDs, not positions, so the cursor
/// stays on its item when others come and go.
///
/// Call [`update`](Self::update) with the newest entries before anything else.
pub struct ListState<Id> {
    filter: String,
    /// Whether a cursor on the first row stays there when others come first.
    follows_first: bool,
    place: RefCell<Place<Id>>,
    /// The first visible row, and how many fit.
    offset: Cell<usize>,
    height: Cell<usize>,
    /// How many lines of an item too tall for the screen are scrolled away, and
    /// how many can be.
    inside: Cell<usize>,
    most_inside: Cell<usize>,
    /// Whether the view stays where it is as long as the cursor is in it. The
    /// keys end that.
    is_held: Cell<bool>,
    /// Lines that the wheel wants to scroll with the next frame.
    wheel: Cell<isize>,
}

struct Place<Id> {
    cursor: Option<Id>,
    is_first: bool,
    /// Every item, and those that the filter lets through.
    all: Vec<Id>,
    shown: Vec<Id>,
    selected: Vec<Id>,
}

impl<Id: Clone + PartialEq> ListState<Id> {
    pub fn new() -> Self {
        let place = Place {
            cursor: None,
            is_first: true,
            all: Vec::new(),
            shown: Vec::new(),
            selected: Vec::new(),
        };
        Self {
            filter: String::new(),
            follows_first: false,
            place: RefCell::new(place),
            offset: Cell::new(0),
            height: Cell::new(0),
            inside: Cell::new(0),
            most_inside: Cell::new(0),
            is_held: Cell::new(false),
            wheel: Cell::new(0),
        }
    }

    /// For lists that grow at the top: until the cursor leaves the first row, it
    /// stays on the newest entry.
    pub fn following_first() -> Self {
        Self {
            follows_first: true,
            ..Self::new()
        }
    }

    /// Takes over the newest entries, in the order of the list. A cursor whose
    /// item is gone or hidden goes to the nearest one.
    pub fn update<'a, E>(&self, entries: impl IntoIterator<Item = &'a E>)
    where
        E: Entry<Id = Id> + 'a,
    {
        let entries = entries.into_iter().map(|e| (e.id(), self.matches(e)));
        let (all, matching): (Vec<Id>, Vec<bool>) = entries.unzip();
        let pairs = all.iter().zip(matching);
        let shown = pairs.filter(|(_, matches)| *matches);
        let shown: Vec<Id> = shown.map(|(id, _)| id.clone()).collect();
        let mut place = self.place.borrow_mut();
        let selected = all.iter().filter(|id| place.selected.contains(id));
        place.selected = selected.cloned().collect();
        // An item that is gone still has its place in the old order.
        if place.cursor.as_ref().is_none_or(|id| all.contains(id)) {
            place.all = all;
        }
        let target = if self.follows_first && place.is_first {
            shown.first().cloned()
        } else {
            nearest(place.cursor.as_ref(), &place.all, &shown)
        };
        if target.is_some() {
            if place.cursor != target {
                self.inside.set(0);
            }
            place.cursor = target;
        }
        place.shown = shown;
    }

    /// Whether the filter lets the entry through.
    pub fn matches(&self, entry: &impl Entry<Id = Id>) -> bool {
        let wanted = self.filter.trim().to_lowercase();
        wanted.is_empty() || entry.matches(&wanted)
    }

    /// The item under the cursor, unless the filter hides everything.
    pub fn current(&self) -> Option<Id> {
        let place = self.place.borrow();
        let cursor = place.cursor.clone();
        cursor.filter(|id| place.shown.contains(id))
    }

    /// The number of the row under the cursor, from 1, and of all shown rows.
    pub fn position(&self) -> Option<(usize, usize)> {
        let place = self.place.borrow();
        let index = place.index()?;
        Some((index + 1, place.shown.len()))
    }

    /// Goes down, or up if `steps` is negative, and stops at the ends.
    pub fn move_by(&mut self, steps: isize) {
        self.is_held.set(false);
        let place = self.place.get_mut();
        let last = place.shown.len().saturating_sub(1);
        if let Some(index) = place.index() {
            let target = index.saturating_add_signed(steps).min(last);
            if target != index {
                self.inside.set(0);
            }
            place.cursor = place.shown.get(target).cloned();
            place.is_first = target == 0;
        }
    }

    /// Puts the cursor on an item without moving the view. `false` if the item
    /// is not shown.
    pub fn go_to(&self, id: &Id) -> bool {
        let mut place = self.place.borrow_mut();
        let Some(index) = place.shown.iter().position(|shown| shown == id) else {
            return false;
        };
        if place.cursor.as_ref() != Some(id) {
            self.inside.set(0);
        }
        place.cursor = Some(id.clone());
        place.is_first = index == 0;
        self.is_held.set(true);
        true
    }

    /// Scrolls with the next frame, which knows how many lines there are. An
    /// item too tall for the screen is scrolled to its end first.
    pub fn turn_wheel(&mut self, lines: isize) {
        let inside = self.inside.get().saturating_add_signed(lines);
        let inside = inside.min(self.most_inside.get());
        if inside == self.inside.get() {
            self.wheel.set(self.wheel.get() + lines);
        }
        self.inside.set(inside);
    }

    /// The lines in view after the wheel, if it was used. From then on the view
    /// is held.
    pub fn take_wheel(&self, total: usize, height: usize) -> Option<Range<usize>> {
        let lines = self.wheel.take();
        if lines == 0 {
            return None;
        }
        let last = total.saturating_sub(height);
        let first = self.offset.get().saturating_add_signed(lines).min(last);
        self.hold(first);
        Some(first..first + height)
    }

    /// Keeps the view at this line as long as the cursor is in it.
    pub fn hold(&self, first: usize) {
        self.offset.set(first);
        self.is_held.set(true);
    }

    pub fn top(&mut self) {
        self.inside.set(0);
        self.move_by(isize::MIN);
    }

    pub fn bottom(&mut self) {
        self.move_by(isize::MAX);
    }

    /// Goes half a page down, or up if `direction` is -1. An item too tall for
    /// the screen is scrolled to its end first.
    pub fn half_page(&mut self, direction: isize) {
        self.is_held.set(false);
        let half = isize::try_from(self.height.get() / 2).unwrap_or(1).max(1);
        let steps = direction * half;
        let inside = self.inside.get();
        let target = inside.saturating_add_signed(steps);
        let target = target.min(self.most_inside.get());
        if target == inside {
            return self.move_by(steps);
        }
        self.inside.set(target);
        // Who reads on in the newest item does not want to lose it to a newer one.
        let place = self.place.get_mut();
        place.is_first = target == 0 && place.index() == Some(0);
    }

    pub fn filter(&self) -> &str {
        &self.filter
    }

    pub fn is_filtered(&self) -> bool {
        !self.filter.is_empty()
    }

    fn has_match(&self) -> bool {
        self.is_filtered() && self.current().is_some()
    }

    /// Spaces alone filter nothing.
    pub fn set_filter(&mut self, text: &str) {
        let is_blank = text.trim().is_empty();
        self.filter = if is_blank { "" } else { text }.to_string();
        if is_blank {
            // What the filter has found keeps the cursor.
            let place = self.place.get_mut();
            place.is_first = place.cursor.is_none() || place.cursor.as_ref() == place.all.first();
        }
    }

    /// The commands for the top line that every list has.
    pub fn hints(&self) -> Vec<Cmd> {
        let can_clear = !self.filter.is_empty() || !self.selected().is_empty();
        let back = can_clear.then_some(Cmd::Back);
        back.into_iter().chain([Cmd::Filter]).collect()
    }

    /// Selects the item under the cursor, or takes it out of the selection.
    pub fn toggle_select(&mut self) {
        let Some(id) = self.current() else {
            return;
        };
        let selected = &mut self.place.get_mut().selected;
        match selected.iter().position(|other| *other == id) {
            Some(index) => {
                selected.remove(index);
            }
            None => selected.push(id),
        }
    }

    /// The selected items in the order of the list, hidden ones included.
    pub fn selected(&self) -> Vec<Id> {
        self.place.borrow().selected.clone()
    }

    pub fn clear_selection(&mut self) {
        self.place.get_mut().selected.clear();
    }

    /// Takes these items out of the selection.
    pub fn deselect(&self, ids: &[Id]) {
        let mut place = self.place.borrow_mut();
        place.selected.retain(|id| !ids.contains(id));
    }

    /// Runs the commands that every list has. `false` means that this was not
    /// one of them, that there was nothing for `Back` to clear, or no match.
    pub fn on_cmd(&mut self, cmd: Cmd) -> bool {
        match cmd {
            Cmd::MoveDown => self.move_by(1),
            Cmd::MoveUp => self.move_by(-1),
            // The filter hides everything else, so the next row is a match.
            Cmd::NextMatch if self.has_match() => self.move_by(1),
            Cmd::PreviousMatch if self.has_match() => self.move_by(-1),
            Cmd::Top => self.top(),
            Cmd::Bottom => self.bottom(),
            Cmd::HalfDown => self.half_page(1),
            Cmd::HalfUp => self.half_page(-1),
            Cmd::Back if !self.selected().is_empty() => self.clear_selection(),
            Cmd::Back if !self.filter.is_empty() => self.set_filter(""),
            _ => return false,
        }
        true
    }

    /// The first row to draw when `height` of `total` rows fit. As little as
    /// possible moves. `see` are the rows to bring into view, such as the one
    /// under the cursor and its heading; if they do not fit, the rows of the
    /// `cursor` win. If even those do not fit, [`half_page`](Self::half_page)
    /// goes through them.
    pub fn scroll(
        &self,
        see: Range<usize>,
        cursor: Range<usize>,
        total: usize,
        height: usize,
    ) -> usize {
        let last = total.saturating_sub(height);
        let held = self.offset.get().min(last);
        if self.is_held.get() && held <= cursor.start && cursor.end <= held + height {
            self.inside.set(0);
            self.most_inside.set(0);
            self.offset.set(held);
            self.height.set(height);
            return held;
        }
        let sees_cursor = see.start + height > cursor.start;
        let start = if sees_cursor { see.start } else { cursor.start };
        let most_inside = cursor.end.saturating_sub(start + height);
        let inside = self.inside.get().min(most_inside);
        let offset = if most_inside > 0 {
            start + inside
        } else {
            self.offset
                .get()
                .max(see.end.saturating_sub(height))
                .min(see.start)
                .max(cursor.end.saturating_sub(height))
                .min(last)
        };
        self.inside.set(inside);
        self.most_inside.set(most_inside);
        self.offset.set(offset);
        self.height.set(height);
        offset
    }
}

impl<Id: PartialEq> Place<Id> {
    /// Where the cursor is among the shown items.
    fn index(&self) -> Option<usize> {
        let cursor = self.cursor.as_ref()?;
        self.shown.iter().position(|id| id == cursor)
    }
}

/// The shown item at the cursor or else the next one, the one before, or the
/// first. `order` holds the cursor and its neighbors.
fn nearest<Id: Clone + PartialEq>(cursor: Option<&Id>, order: &[Id], shown: &[Id]) -> Option<Id> {
    let start = order.iter().position(|id| Some(id) == cursor).unwrap_or(0);
    let (before, after) = order.split_at(start);
    let mut candidates = after.iter().chain(before.iter().rev());
    let found = candidates.find(|id| shown.contains(id));
    found.or(shown.first()).cloned()
}

#[cfg(test)]
mod tests;
