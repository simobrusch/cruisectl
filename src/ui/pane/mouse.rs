//! What the mouse does in a pane: a program that asked for it gets it while the
//! user types. Everywhere else it selects text and scrolls.

use crossterm::event::{KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::Rect;

use super::reader::Place;
use super::{Pane, Wish};
use crate::protocol::{Input, ToEngine};
use crate::terminal::{Button, Held, MouseAction, MouseEvents, MouseInput};

/// How far one step of the wheel goes.
const LINES: isize = 3;

/// The button that is down, and for whom.
#[derive(Debug, Default)]
pub struct Pointer {
    /// The program saw these going down, so it also gets the rest.
    held: Vec<MouseButton>,
    /// Where a selection may begin.
    start: Option<Start>,
}

#[derive(Debug, Clone, Copy)]
struct Start {
    column: u16,
    row: u16,
    /// Once the pointer has moved: the place in the text.
    place: Option<Place>,
}

impl Pointer {
    /// Forgets the selection that began.
    pub fn stop(&mut self) {
        self.start = None;
    }
}

/// What a mouse event led to.
#[derive(Debug, PartialEq)]
pub enum Pointed {
    /// These go to the engine.
    Sent(Vec<ToEngine>),
    Wish(Wish),
    /// It is for whatever lies around the pane.
    Nothing,
}

impl Pane {
    /// `area` is where the pane was drawn. The rest of a drag comes here too, also
    /// from outside of it.
    pub fn on_mouse(&mut self, event: MouseEvent, area: Rect) -> Pointed {
        let shift = event.modifiers.contains(KeyModifiers::SHIFT);
        if let MouseEventKind::Down(button) = event.kind {
            self.let_go(button);
        }
        if self.is_held(event.kind) || (!shift && self.is_for_program(event.kind)) {
            return self.pass_on(event, area);
        }
        // With Shift, the terminal around us selects.
        if shift {
            return Pointed::Wish(Wish::Say(""));
        }
        let (column, row) = self.place_in(event, area);
        match event.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                self.pointer.start = Some(Start {
                    column,
                    row,
                    place: None,
                });
                Pointed::Wish(Wish::Say(""))
            }
            MouseEventKind::Drag(MouseButton::Left) => {
                self.select_to(column, row);
                Pointed::Wish(Wish::Say(""))
            }
            MouseEventKind::Up(MouseButton::Left) => self.on_button_up(column, row),
            MouseEventKind::ScrollDown => self.scroll(LINES),
            MouseEventKind::ScrollUp => self.scroll(-LINES),
            _ => Pointed::Nothing,
        }
    }

    /// Whether this goes on with something that the pointer began here.
    pub fn has_pointer(&self, kind: MouseEventKind) -> bool {
        use MouseEventKind::{Drag, Up};
        let is_left = matches!(kind, Drag(MouseButton::Left) | Up(MouseButton::Left));
        self.is_held(kind) || (is_left && self.pointer.start.is_some())
    }

    /// The button goes down anew. If it did before, its end got lost.
    pub fn let_go(&mut self, button: MouseButton) {
        self.pointer.held.retain(|held| *held != button);
        if button == MouseButton::Left {
            self.pointer.stop();
        }
    }

    fn is_held(&self, kind: MouseEventKind) -> bool {
        use MouseEventKind::{Drag, Up};
        matches!(kind, Drag(button) | Up(button) if self.pointer.held.contains(&button))
    }

    fn is_for_program(&self, kind: MouseEventKind) -> bool {
        use MouseEventKind::{Down, ScrollDown, ScrollLeft, ScrollRight, ScrollUp};
        let modes = self.view().modes;
        let has_mouse = modes.mouse != MouseEvents::None;
        let is_live = !self.is_reading() && !self.has_ended();
        match kind {
            Down(_) => has_mouse && is_live && self.is_typing(),
            // An editor has no history that we could scroll.
            ScrollDown | ScrollUp | ScrollLeft | ScrollRight => {
                let scrolls = has_mouse || modes.wheel_as_arrows;
                let is_here = self.is_typing() && has_mouse;
                is_live && (is_here || (modes.alternate_screen && scrolls))
            }
            _ => false,
        }
    }

    fn pass_on(&mut self, event: MouseEvent, area: Rect) -> Pointed {
        let Some(action) = action(event.kind) else {
            return Pointed::Nothing;
        };
        match event.kind {
            MouseEventKind::Down(button) => self.pointer.held.push(button),
            MouseEventKind::Up(button) => self.pointer.held.retain(|held| *held != button),
            _ => {}
        }
        let (column, row) = self.place_in(event, area);
        let held = [
            (KeyModifiers::SHIFT, Held::SHIFT),
            (KeyModifiers::ALT, Held::ALT),
            (KeyModifiers::CONTROL, Held::CTRL),
        ];
        let is_held = |(flag, _): &(KeyModifiers, _)| event.modifiers.contains(*flag);
        let held = held.into_iter().filter(is_held);
        let input = Input::Mouse(MouseInput {
            action,
            column,
            row,
            held: held.fold(Held::default(), |held, (_, key)| held.with(key)),
        });
        // What was typed before a click comes before it.
        let mut told = self.flush();
        told.extend(self.send(vec![input]));
        Pointed::Sent(told)
    }

    /// The cell of the program under the pointer, or the nearest one.
    fn place_in(&self, event: MouseEvent, area: Rect) -> (u16, u16) {
        let column = event.column.saturating_sub(area.x);
        let row = event.row.saturating_sub(area.y);
        let last = |length: u16| length.saturating_sub(1);
        let (first_column, first_row) = self.first_cell(area);
        (
            first_column.saturating_add(column.min(last(area.width))),
            first_row.saturating_add(row.min(last(area.height))),
        )
    }

    /// Selecting is reading, so the keys are for us from then on.
    fn select_to(&mut self, column: u16, row: u16) {
        let Some(start) = self.pointer.start else {
            return;
        };
        if start.place.is_none() && (start.column, start.row) == (column, row) {
            return;
        }
        self.leave_typing();
        let reader = self.reader();
        let from = start
            .place
            .unwrap_or_else(|| reader.place_at(start.column, start.row));
        let to = reader.place_at(column, row);
        reader.select(from, to);
        self.pointer.start = Some(Start {
            place: Some(from),
            ..start
        });
    }

    /// Without a move in between it was a click: on a link, or to put the cursor
    /// there.
    fn on_button_up(&mut self, column: u16, row: u16) -> Pointed {
        let start = self.pointer.start.take();
        if start.is_none_or(|start| start.place.is_some()) {
            return Pointed::Wish(Wish::Say(""));
        }
        let was_reading = self.is_reading();
        let reader = self.reader();
        let place = reader.place_at(column, row);
        let link = reader.link_at(place).map(String::from);
        if was_reading {
            reader.clear_selection();
            reader.go_to(place);
        } else {
            self.resume();
        }
        Pointed::Wish(link.map_or(Wish::Say(""), Wish::Link))
    }

    /// Back at the newest line, the view is live again.
    fn scroll(&mut self, lines: isize) -> Pointed {
        let was_reading = self.is_reading();
        if was_reading || lines < 0 {
            let reader = self.reader();
            reader.scroll(lines);
            let is_done = lines > 0 && reader.below() == 0 && !reader.has_selection();
            if is_done {
                self.resume();
            }
        }
        Pointed::Wish(Wish::Say(""))
    }
}

fn action(kind: MouseEventKind) -> Option<MouseAction> {
    let button = |button| match button {
        MouseButton::Left => Button::Left,
        MouseButton::Middle => Button::Middle,
        MouseButton::Right => Button::Right,
    };
    Some(match kind {
        MouseEventKind::Down(which) => MouseAction::Press(button(which)),
        MouseEventKind::Up(which) => MouseAction::Release(button(which)),
        MouseEventKind::Drag(which) => MouseAction::Drag(button(which)),
        MouseEventKind::ScrollUp => MouseAction::WheelUp,
        MouseEventKind::ScrollDown => MouseAction::WheelDown,
        MouseEventKind::ScrollLeft => MouseAction::WheelLeft,
        MouseEventKind::ScrollRight => MouseAction::WheelRight,
        // Never asked for, because it would wake us with every move.
        MouseEventKind::Moved => return None,
    })
}
