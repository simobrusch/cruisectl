//! What the mouse does in a pane: a program that asked for it gets it while the
//! user types. Everywhere else it selects text and scrolls.

use crossterm::event::{KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::Rect;

use super::reader::Reader;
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
    /// Where the button went down last, and the column and the row of the program
    /// in the top left corner then. The text must not jump under the pointer.
    part: Option<(Rect, (u16, u16))>,
}

#[derive(Debug)]
struct Start {
    /// The cell of the program under the pointer.
    cell: (u16, u16),
    /// The line under it, as the engine counts them. The program can write on, and
    /// older lines can arrive, but this stays the same text.
    line: u64,
    column: u16,
    has_moved: bool,
    /// If the view was live: its text at that moment.
    reader: Option<Reader>,
}

impl Pointer {
    /// Forgets the selection that began.
    pub fn stop(&mut self) {
        self.start = None;
    }

    /// Whether a button is down that may select, and the part to show there.
    pub(super) fn part_in(&self, area: Rect) -> Option<(bool, (u16, u16))> {
        let (_, first) = self.part.filter(|(place, _)| *place == area)?;
        Some((self.start.is_some(), first))
    }

    pub(super) fn forget_part(&mut self) {
        self.part = None;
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
                self.press(column, row, area);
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
        let pressed = self.pointer.part_in(area).filter(|(is_down, _)| *is_down);
        let first = pressed.map_or_else(|| self.first_cell(area), |(_, first)| first);
        let (first_column, first_row) = first;
        (
            first_column.saturating_add(column.min(last(area.width))),
            first_row.saturating_add(row.min(last(area.height))),
        )
    }

    fn press(&mut self, column: u16, row: u16, area: Rect) {
        self.pointer.part = Some((area, self.first_cell(area)));
        let fresh = match &self.reader {
            Some(_) => None,
            None => Some(Reader::new(&self.view)),
        };
        let start = self.reader.as_ref().or(fresh.as_ref()).map(|reader| {
            let place = reader.place_at(column, row);
            (reader.number_of(place.line), place.column)
        });
        self.pointer.start = start.map(|(line, start)| Start {
            cell: (column, row),
            line,
            column: start,
            has_moved: false,
            reader: fresh,
        });
    }

    /// From now on, this shows the text as it was when the button went down.
    fn stand_still(&mut self) {
        if self.reader.is_none()
            && let Some(start) = &mut self.pointer.start
        {
            self.reader = start.reader.take();
        }
    }

    /// Selecting is reading, so the keys are for us from then on.
    fn select_to(&mut self, column: u16, row: u16) {
        let start = self.pointer.start.as_ref();
        if start.is_none_or(|start| !start.has_moved && start.cell == (column, row)) {
            return;
        }
        self.leave_typing();
        self.stand_still();
        let both = self.pointer.start.as_mut().zip(self.reader.as_mut());
        let from = both.and_then(|(start, reader)| {
            start.has_moved = true;
            let from = reader.place_of(start.line, start.column)?;
            Some((reader, from))
        });
        // The user has gone back to the live view meanwhile.
        let Some((reader, from)) = from else {
            return self.pointer.stop();
        };
        reader.select(from, reader.place_at(column, row));
    }

    /// Without a move in between it was a click: on a link, or to put the cursor
    /// there.
    fn on_button_up(&mut self, column: u16, row: u16) -> Pointed {
        let start = self.pointer.start.take();
        let Some(start) = start.filter(|start| !start.has_moved) else {
            return Pointed::Wish(Wish::Say(""));
        };
        let reader = self.reader.as_ref().or(start.reader.as_ref());
        let place = reader.map(|reader| reader.place_at(column, row));
        let link = reader.zip(place).and_then(|(reader, place)| {
            let link = reader.link_at(place)?;
            Some(link.to_string())
        });
        if let Some((reader, place)) = self.reader.as_mut().zip(place) {
            reader.clear_selection();
            reader.go_to(place);
        }
        Pointed::Wish(link.map_or(Wish::Say(""), Wish::Link))
    }

    /// Back at the newest line, the view is live again.
    fn scroll(&mut self, lines: isize) -> Pointed {
        let was_reading = self.is_reading();
        if was_reading || lines < 0 {
            self.stand_still();
            let is_pressed = self.pointer.start.is_some();
            let reader = self.reader();
            reader.scroll(lines);
            let is_busy = is_pressed || reader.has_selection();
            let is_done = lines > 0 && reader.below() == 0 && !is_busy;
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
