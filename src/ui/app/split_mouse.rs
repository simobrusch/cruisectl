//! The mouse between panes: choosing one, and dragging borders, titles and
//! sessions. Each drag ends in the same change as its key.

use crossterm::event::{KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use jiff::Timestamp;
use ratatui::layout::{Position, Rect};
use uuid::Uuid;

use super::shown::was_before;
use super::split::TOO_MANY;
use super::{App, Effect};
use crate::ui::hits::{Pane as Area, Spot, Target};
use crate::ui::layout::{Border, PaneId, Tabs, Zone};
use crate::ui::pane::Pane;

/// How far one step of the wheel goes.
const LINES: isize = 3;
const NOWHERE: &str = "Drop it on a pane. Esc cancels.";

/// Something that the pointer holds.
#[derive(Debug)]
pub(super) enum Drag {
    /// The border moves along. This is how it was before.
    Border(Border, Box<Tabs>),
    Moving(Load, Pull),
}

/// What is moved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Load {
    Pane(PaneId),
    /// A session from the list.
    Session(Uuid),
}

/// How far it went.
#[derive(Debug, Clone, Copy)]
pub(super) struct Pull {
    from: Position,
    /// `None` until it is more than a click with a trembling hand.
    at: Option<Position>,
}

impl Pull {
    pub fn new(from: Position) -> Self {
        Self { from, at: None }
    }

    pub fn at(self) -> Option<Position> {
        self.at
    }

    pub fn to(self, at: Position) -> Self {
        let is_far = at.x.abs_diff(self.from.x) > 1 || at.y != self.from.y;
        let at = (is_far || self.at.is_some()).then_some(at);
        Self { at, ..self }
    }
}

impl Drag {
    pub fn is_of_border(&self) -> bool {
        matches!(self, Self::Border(..))
    }
}

/// Where something lands, and in which words.
pub(super) struct Landing {
    pub area: Option<Rect>,
    pub text: String,
}

impl App {
    /// `None` if the event is for the pane with the focus, or for something else
    /// than panes.
    pub(super) fn on_split_mouse(
        &mut self,
        event: MouseEvent,
        now: Timestamp,
    ) -> Option<Vec<Effect>> {
        let is_covered = self.help.is_some() || self.dialog().is_some() || self.too_small.get();
        if !self.panes.is_shown || is_covered {
            self.end_drag();
            return None;
        }
        let place = Position::new(event.column, event.row);
        if self.panes.drag.is_some() {
            match event.kind {
                MouseEventKind::Drag(MouseButton::Left) => return self.pull_to(place),
                MouseEventKind::Up(MouseButton::Left) => return self.drop_at(place),
                // The end of the drag got lost: no button is down any more.
                MouseEventKind::Moved => {
                    self.end_drag();
                    return Some(Vec::new());
                }
                _ => self.end_drag(),
            }
        }
        // The terminal around us selects.
        if event.modifiers.contains(KeyModifiers::SHIFT) {
            return None;
        }
        match event.kind {
            MouseEventKind::Down(button) => self.press_at(place, button, now),
            MouseEventKind::ScrollUp => self.scroll_other(event, -LINES),
            MouseEventKind::ScrollDown => self.scroll_other(event, LINES),
            _ => None,
        }
    }

    fn press_at(
        &mut self,
        place: Position,
        button: MouseButton,
        now: Timestamp,
    ) -> Option<Vec<Effect>> {
        let target = self.hits.at(place).map(|hit| hit.target);
        if !self.panes.area.get().contains(place) || self.is_behind_message(place) {
            return None;
        }
        let pane = self.pane_at(place);
        let is_other = pane.is_some_and(|pane| pane != self.panes.focused());
        let is_left = button == MouseButton::Left;
        let session = match &target {
            Some(Target::Spot(Spot::Session(id))) if is_left => Some(*id),
            _ => None,
        };
        let is_ours = matches!(
            target,
            Some(Target::Title(_) | Target::Border(_) | Target::PaneTab(_))
        );
        if !(is_ours || is_other) {
            self.hold_row(session, place, now);
            return None;
        }
        let is_early = was_before(now, self.drawn_at.get());
        if (is_early && !self.takes_early(place, now, false)) || !self.is_same_place() {
            self.last_click = None;
            return Some(Vec::new());
        }
        self.take_hit(place);
        if self.prompt.is_some() {
            self.leave_prompt();
        }
        self.follow_story();
        match target {
            Some(Target::PaneTab(tab)) => self.arrange(self.panes.tabs.go_to(tab)),
            Some(Target::Border(border)) if is_left => {
                let before = Box::new(self.panes.tabs.clone());
                self.panes.drag = Some(Drag::Border(border, before));
            }
            Some(Target::Border(_)) => {}
            target => {
                if let Some(pane) = pane.filter(|_| is_other) {
                    self.arrange(self.panes.tabs.focus_on(pane));
                }
                self.hold(target.as_ref(), is_left, place, now);
            }
        }
        Some(Vec::new())
    }

    /// The click selects the row as always, and may be the start of a drag.
    fn hold_row(&mut self, session: Option<Uuid>, place: Position, now: Timestamp) {
        let is_there = self.prompt.is_none() && !was_before(now, self.drawn_at.get());
        let load = session.filter(|_| is_there).map(Load::Session);
        self.panes.drag = load.map(|load| Drag::Moving(load, Pull::new(place)));
    }

    /// The pane has the focus now. What was pressed there can become a drag.
    fn hold(&mut self, target: Option<&Target>, is_left: bool, place: Position, now: Timestamp) {
        let load = match target {
            Some(Target::Title(pane)) if self.panes.count() > 1 => Load::Pane(*pane),
            Some(Target::Spot(Spot::Session(id))) if is_left => {
                let spot = Spot::Session(*id);
                let page = self.pages.get_mut(self.open);
                let both = page.zip(self.snapshot.as_ref());
                if both.is_some_and(|(page, s)| page.screen.select(&spot, s)) {
                    self.note_click(Target::Spot(spot), place, now);
                }
                Load::Session(*id)
            }
            _ => return,
        };
        if is_left {
            self.panes.drag = Some(Drag::Moving(load, Pull::new(place)));
        }
    }

    /// A long message lies over the lowest rows of the panes.
    pub(super) fn is_behind_message(&self, place: Position) -> bool {
        self.covered.get().contains(place)
    }

    /// `None` between the panes and outside.
    fn pane_at(&self, place: Position) -> Option<PaneId> {
        let layout = self.panes.layout();
        let mut panes = layout.panes.iter();
        let placed = panes.find(|placed| placed.area.contains(place));
        placed.map(|placed| placed.pane)
    }

    fn pull_to(&mut self, place: Position) -> Option<Vec<Effect>> {
        match self.panes.drag.as_mut()? {
            Drag::Border(border, _) => {
                let border = border.clone();
                let space = self.panes.space();
                let tabs = &self.panes.tabs;
                self.panes.tabs = tabs.change(|tab| tab.drag_border(space, &border, place));
            }
            Drag::Moving(_, pull) => *pull = pull.to(place),
        }
        self.last_click = self.last_click.take().filter(|_| !self.is_dragging());
        Some(Vec::new())
    }

    fn drop_at(&mut self, place: Position) -> Option<Vec<Effect>> {
        self.pull_to(place)?;
        let result = match self.panes.drag.as_ref()? {
            Drag::Border(..) => None,
            Drag::Moving(_, Pull { at: None, .. }) => {
                self.panes.drag = None;
                return Some(Vec::new());
            }
            Drag::Moving(load, Pull { at: Some(at), .. }) => self.landed(*load, *at),
        };
        self.panes.drag = None;
        match result {
            Some((Some(tabs), ..)) => self.arrange(tabs),
            Some((None, ..)) => self.messages.inform(TOO_MANY),
            None => {}
        }
        Some(Vec::new())
    }

    /// The arrangement after a drop here, with the pane that it hits and where.
    /// Without an arrangement, there is no room for one more pane.
    fn landed(&self, load: Load, at: Position) -> Option<(Option<Tabs>, PaneId, Zone)> {
        let (onto, zone) = self.panes.tab().drop_zone(self.panes.space(), at)?;
        let tabs = &self.panes.tabs;
        let tabs = match load {
            Load::Pane(pane) if pane == onto => return None,
            Load::Pane(pane) => Some(tabs.change(|tab| tab.drop_pane(pane, onto, zone))),
            Load::Session(id) => tabs.drop_new(self.shows_of(id), onto, zone),
        };
        Some((tabs, onto, zone))
    }

    /// Whether something is on its way, apart from a border.
    pub(super) fn is_dragging(&self) -> bool {
        matches!(
            self.panes.drag,
            Some(Drag::Moving(_, Pull { at: Some(_), .. }))
        )
    }

    /// Where the pointer would drop what it holds.
    pub(super) fn landing(&self) -> Option<Landing> {
        if let Some(text) = self.story_landing_text() {
            return Some(Landing { area: None, text });
        }
        let Some(Drag::Moving(load, Pull { at: Some(at), .. })) = self.panes.drag else {
            return None;
        };
        let Some((tabs, onto, zone)) = self.landed(load, at) else {
            let text = NOWHERE.into();
            return Some(Landing { area: None, text });
        };
        let Some(tabs) = tabs else {
            let text = TOO_MANY.into();
            return Some(Landing { area: None, text });
        };
        let layout = self.panes.layout_of(&tabs);
        let focused = tabs.current().focused();
        let placed = layout.panes.iter().find(|x| x.pane == focused);
        let old = self.pane_name(onto);
        let text = match (load, zone) {
            (Load::Pane(pane), Zone::Edge(_)) => format!("{} moves here.", self.pane_name(pane)),
            (Load::Pane(pane), Zone::Middle) => {
                format!("{} changes places with {old}.", self.pane_name(pane))
            }
            (Load::Session(id), Zone::Edge(_)) => format!("{} opens here.", self.name_of(id)),
            (Load::Session(id), Zone::Middle) => {
                let terminal = self.panes.terminal_in(onto);
                let runs = terminal.is_some_and(|x| !x.has_ended() && !x.is_of(id));
                let rest = if runs {
                    format!(" {old} keeps running.")
                } else {
                    String::new()
                };
                format!("{} takes this place.{rest}", self.name_of(id))
            }
        };
        let area = placed.map(|placed| placed.inner);
        Some(Landing { area, text })
    }

    /// Cancels the drag of a session that is gone. Call this after each snapshot.
    pub(super) fn follow_session_held(&mut self) {
        if let Some(Drag::Moving(Load::Session(id), _)) = self.panes.drag
            && self.session_name(id).is_none()
        {
            self.end_drag();
        }
    }

    /// Without a release. A border stays where it is, and nothing is dropped.
    pub(super) fn end_drag(&mut self) {
        self.put_story_back();
        self.panes.drag = None;
    }

    /// Everything is as before the drag. Returns whether there was one.
    pub(super) fn cancel_drag(&mut self) -> bool {
        let had_effect = self.can_cancel_drag();
        self.put_story_back();
        if let Some(Drag::Border(_, before)) = self.panes.drag.take() {
            self.panes.tabs = *before;
        }
        had_effect
    }

    pub(super) fn can_cancel_drag(&self) -> bool {
        match &self.panes.drag {
            Some(Drag::Border(_, before)) => **before != self.panes.tabs,
            _ => self.is_dragging() || self.is_dragging_story(),
        }
    }

    /// The wheel scrolls what is under the pointer, and the focus stays.
    fn scroll_other(&mut self, event: MouseEvent, lines: isize) -> Option<Vec<Effect>> {
        let place = Position::new(event.column, event.row);
        let pane = self.pane_at(place)?;
        if pane == self.panes.focused() || self.is_behind_message(place) {
            return None;
        }
        self.last_click = None;
        let is_dead = self.engine != super::Engine::Connected;
        if self.panes.terminal_in(pane).is_some_and(Pane::has_view) {
            let effects = self.point_in_pane(pane, event, is_dead);
            return Some(effects.unwrap_or_default());
        }
        let snapshot = self.snapshot.as_ref()?;
        if let Some(shelved) = self.panes.stories.get_mut(&pane) {
            shelved.detail.wheel(lines, snapshot);
        } else if self.is_list(pane) {
            let page = self.pages.get_mut(self.open)?;
            page.screen.wheel(&Area::List, lines, snapshot);
        }
        Some(Vec::new())
    }
}
