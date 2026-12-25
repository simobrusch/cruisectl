//! A story that the mouse drags. The drop sends the same action as the key for
//! it, so the engine asks, checks and undoes it in the same way.

use crossterm::event::{KeyCode, MouseButton, MouseEvent, MouseEventKind};
use jiff::{SignedDuration, Timestamp};
use ratatui::layout::Position;

use super::shown::was_before;
use super::split_mouse::Pull;
use super::{App, Effect};
use crate::domain::{ItemRef, StoryKey};
use crate::ui::hits::{Pane, Spot, Target};
use crate::ui::screens::dragging::{Drags, Held, Landing};
use crate::ui::text::clean;

/// How long the pointer rests at the edge of a list before it scrolls, and then
/// after each row.
const FIRST_ROW: SignedDuration = SignedDuration::from_millis(300);
const NEXT_ROW: SignedDuration = SignedDuration::from_millis(100);

/// A story under the pointer since the button went down on it.
#[derive(Debug)]
pub(super) struct Carry {
    key: StoryKey,
    pull: Pull,
    /// When the list scrolls next.
    next_row: Option<Timestamp>,
    /// Whether the rows may have moved under the pointer.
    has_scrolled: bool,
}

impl Carry {
    /// `None` as long as it can be a click.
    fn held(&self) -> Option<Held> {
        let at = self.pull.at()?;
        let key = self.key.clone();
        Some(Held { key, at })
    }
}

impl App {
    /// The click has selected what is there. If that is a story, it can be dragged
    /// from now on.
    pub(super) fn take_story(&mut self, place: Position) {
        self.carry = None;
        let Some(Target::Spot(Spot::Item(ItemRef::Story(key)))) =
            self.hits.at(place).map(|hit| hit.target)
        else {
            return;
        };
        let is_selected = self.subject().into_current() == Some(ItemRef::Story(key.clone()));
        if is_selected && self.drags().is_some() {
            self.carry = Some(Carry {
                key,
                pull: Pull::new(place),
                next_row: None,
                has_scrolled: false,
            });
        }
    }

    /// The open screen, if stories can be dragged there and nothing lies on top.
    fn drags(&self) -> Option<&dyn Drags> {
        let is_covered = self.help.is_some()
            || self.detail.is_some()
            || self.prompt.is_some()
            || !self.dialogs.is_empty()
            || self.too_small.get()
            || self.fell_back.get();
        let page = self.pages.get(self.open).filter(|_| !is_covered)?;
        page.screen.drags()
    }

    /// `None` if the event is for something else.
    pub(super) fn on_story_mouse(
        &mut self,
        event: MouseEvent,
        now: Timestamp,
    ) -> Option<Vec<Effect>> {
        self.follow_story_held();
        let carry = self.carry.as_mut()?;
        let place = Position::new(event.column, event.row);
        match event.kind {
            MouseEventKind::Drag(MouseButton::Left) => {
                carry.pull = carry.pull.to(place);
                self.show_held();
            }
            MouseEventKind::Up(MouseButton::Left) => return Some(self.drop_story(place, now)),
            MouseEventKind::ScrollDown | MouseEventKind::ScrollUp => {
                carry.has_scrolled = true;
                self.last_click = None;
                let is_down = event.kind == MouseEventKind::ScrollDown;
                let key = if is_down { KeyCode::Down } else { KeyCode::Up };
                return Some(self.on_wheel(place, key, now));
            }
            // The button went down anew, so its end got lost.
            MouseEventKind::Down(MouseButton::Left) => {
                self.put_story_back();
                return None;
            }
            MouseEventKind::Down(_) | MouseEventKind::Moved => {
                let was_dragging = self.is_dragging_story();
                self.put_story_back();
                return was_dragging.then(Vec::new);
            }
            _ => {}
        }
        Some(Vec::new())
    }

    /// The screen marks where the story would land.
    fn show_held(&mut self) {
        let held = self.carry.as_ref().and_then(Carry::held);
        if held.is_some() {
            self.last_click = None;
        }
        if let Some(page) = self.pages.get(self.open)
            && let Some(drags) = page.screen.drags()
        {
            drags.hold(held);
        }
    }

    fn drop_story(&mut self, place: Position, now: Timestamp) -> Vec<Effect> {
        if let Some(carry) = &mut self.carry {
            carry.pull = carry.pull.to(place);
        }
        let landing = self.story_landing();
        // What the user saw when they let go counts.
        let is_early = was_before(now, self.drawn_at.get());
        let has_scrolled = self.carry.as_ref().is_some_and(|carry| carry.has_scrolled);
        let is_seen = !is_early || (!has_scrolled && self.takes_early(place, now, false));
        let has_same_data = {
            let seen = self.seen.borrow();
            seen.as_ref()
                .is_some_and(|seen| seen.snapshots == self.snapshots)
        };
        self.put_story_back();
        match landing {
            Some(Landing::Sends(..)) if !is_seen || !has_same_data => self.say_changed(),
            Some(Landing::Sends(action, _)) => {
                if let Some((drags, snapshot)) = self.drags().zip(self.snapshot.as_ref()) {
                    drags.on_drop(&action, snapshot);
                }
                return self.dispatch(vec![Effect::act(action)]);
            }
            Some(Landing::Refused(why)) => self.messages.inform(&why),
            Some(Landing::Nothing(_)) | None => {}
        }
        Vec::new()
    }

    /// What a drop would do now. `None` if nothing is dragged.
    fn story_landing(&self) -> Option<Landing> {
        let held = self.carry.as_ref()?.held()?;
        let (drags, snapshot) = self.drags().zip(self.snapshot.as_ref())?;
        Some(drags.landing(&held, &self.hits, snapshot))
    }

    /// The same in words, for the message line.
    pub(super) fn story_landing_text(&self) -> Option<String> {
        self.story_landing().map(|landing| landing.text().into())
    }

    pub(super) fn is_dragging_story(&self) -> bool {
        self.carry.as_ref().and_then(Carry::held).is_some() && self.drags().is_some()
    }

    /// The end of a drag, whatever it led to. The cursor may have been left behind
    /// by the scrolling.
    pub(super) fn put_story_back(&mut self) {
        let Some(carry) = self.carry.take() else {
            return;
        };
        self.show_held();
        if let (true, Some(page), Some(snapshot)) = (
            carry.has_scrolled,
            self.pages.get_mut(self.open),
            &self.snapshot,
        ) {
            let spot = Spot::Item(ItemRef::Story(carry.key));
            page.screen.select(&spot, snapshot);
        }
    }

    /// Cancels the drag if something covers the screen or the story is gone. Call
    /// this after each snapshot.
    pub(super) fn follow_story_held(&mut self) {
        let Some(carry) = &self.carry else {
            return;
        };
        let Some((drags, snapshot)) = self.drags().zip(self.snapshot.as_ref()) else {
            return self.put_story_back();
        };
        if drags.has(&carry.key, snapshot) {
            return;
        }
        let was_dragging = carry.held().is_some();
        let name = clean(&carry.key.0);
        self.put_story_back();
        if was_dragging {
            let text = format!("{name} isn't here any more, so nothing was changed.");
            self.messages.inform(&text);
        }
    }

    /// Whether the list goes on scrolling although the pointer rests.
    pub fn is_scrolling(&self) -> bool {
        self.rows_to_scroll() != 0
    }

    fn rows_to_scroll(&self) -> isize {
        let held = self.carry.as_ref().and_then(Carry::held);
        let both = self.drags().zip(held);
        both.map_or(0, |(drags, held)| drags.pull(&held))
    }

    /// Scrolls by a row whenever it is time for one.
    pub(super) fn scroll_at_edge(&mut self, now: Timestamp) {
        self.follow_story_held();
        let rows = self.rows_to_scroll();
        let Some(carry) = &mut self.carry else {
            return;
        };
        if rows == 0 {
            carry.next_row = None;
            return;
        }
        // The clock may have gone back.
        let next = carry.next_row.filter(|next| *next <= now + FIRST_ROW);
        let Some(next) = next else {
            carry.next_row = Some(now + FIRST_ROW);
            return;
        };
        if next > now {
            return;
        }
        carry.next_row = Some(now + NEXT_ROW);
        carry.has_scrolled = true;
        if let (Some(page), Some(snapshot)) = (self.pages.get_mut(self.open), &self.snapshot) {
            page.screen.wheel(&Pane::List, rows, snapshot);
        }
    }
}
