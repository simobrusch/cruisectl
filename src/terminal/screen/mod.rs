//! One program's screen: filter, emulator and what lies between them.

mod steps;

use std::panic::{AssertUnwindSafe, catch_unwind};

use self::steps::{Step, Steps};
use super::Size;
use super::answers::{self, Colors};
use super::effects::{Effect, Effects};
use super::emulator::{Corner, Emulator};
use super::filter::{Filter, Order, Piece};
use super::keyboard::{Keyboard, KeyboardOrder};
use super::mouse::{MouseInput, encode_mouse};
use super::report::{Report, Status};
use super::view::{Modes, Page, View};

/// More is taken in parts. A part of an update that isn't complete costs a
/// copy of the view.
const MAX_INPUT: usize = 16 * 1024;

pub struct Screen {
    /// What the user sees. The program may have more.
    size: Size,
    filter: Filter,
    /// `None` after a crash.
    parts: Option<Parts>,
    /// Shown instead of the emulator's rows: before an update that isn't
    /// finished, and after a crash.
    kept: Option<Kept>,
    /// The number of the last update.
    updates: u64,
    /// A crash that the caller doesn't know of yet.
    crashed: bool,
}

struct Kept {
    view: View,
    corner: Corner,
}

/// What a crash could leave half changed.
struct Parts {
    emulator: Emulator,
    keyboard: Keyboard,
    colors: Colors,
    /// Whether the program has told a status that still counts.
    has_status: bool,
}

impl Screen {
    /// `scrollback` is how many lines are kept above the screen.
    pub fn new(size: Size, scrollback: usize) -> Self {
        let size = size.within_limits();
        let program = size.for_program();
        Self {
            size,
            filter: Filter::new(program),
            parts: Some(Parts {
                emulator: Emulator::new(program, scrollback),
                keyboard: Keyboard::default(),
                colors: Colors::default(),
                has_status: false,
            }),
            kept: None,
            updates: 0,
            crashed: false,
        }
    }

    /// The colors to name when the program asks.
    pub fn set_colors(&mut self, colors: Colors) {
        if let Some(parts) = &mut self.parts {
            parts.colors = colors;
        }
    }

    /// How many bytes the history may take. The oldest lines go first, those of
    /// a program on the alternate screen only after it.
    pub fn set_history_budget(&mut self, bytes: usize) {
        self.guarded(|_, parts| parts.emulator.set_budget(bytes));
    }

    /// What the user sees of it.
    pub fn size(&self) -> Size {
        self.size
    }

    /// The size to tell the program, from 40x4 to 500x200. If the window is
    /// smaller, the view shows the part around the cursor. If it is larger, the
    /// rest of the view stays empty.
    pub fn program_size(&self) -> Size {
        self.size.for_program()
    }

    /// Takes output of the program. Any split gives the same screen, so it can
    /// come in small pieces, with a pause when they take too much time. Only the
    /// oldest lines of a very large history can go a little earlier or later.
    pub fn feed(&mut self, bytes: &[u8]) -> Vec<Effect> {
        let mut effects = Effects::default();
        for input in bytes.chunks(MAX_INPUT) {
            self.guarded(|screen, parts| {
                parts.emulator.mark();
                screen.take(input, parts, &mut effects);
                parts.emulator.count();
                parts.emulator.trim_history();
            });
        }
        self.finished(effects)
    }

    fn take(&mut self, input: &[u8], parts: &mut Parts, effects: &mut Effects) {
        // The steps of an update that began in this input. Only if its end is
        // missing, the view from before has to be kept.
        let mut waiting: Option<Steps> = None;
        let Self {
            filter,
            kept,
            updates,
            size,
            ..
        } = self;
        filter.feed(input, &mut |piece| match piece {
            Piece::Order(Order::Update(true)) => {
                if kept.is_none() && waiting.is_none() {
                    *updates += 1;
                    waiting = Some(Steps::default());
                }
            }
            Piece::Order(Order::Update(false)) => {
                parts.steps(waiting.take(), effects);
                *kept = None;
            }
            Piece::Order(Order::Reset) => {
                parts.steps(waiting.take(), effects);
                *kept = None;
                parts.order(Order::Reset, effects);
            }
            Piece::Order(Order::TellUpdate) => {
                let is_open = kept.is_some() || waiting.is_some();
                let answer = answers::update(is_open);
                match &mut waiting {
                    Some(steps) => steps.push(Step::Answer(answer)),
                    None => effects.answer(answer),
                }
            }
            piece => match &mut waiting {
                Some(steps) => steps.push(piece.into()),
                None => parts.piece(piece, effects),
            },
        });
        if waiting.is_some() {
            parts.emulator.count();
            *kept = Some(parts.shown(*size));
            parts.emulator.mark();
            parts.steps(waiting, effects);
        }
    }

    /// Lets the program draw the rest itself. An open update is shown.
    pub fn resize(&mut self, size: Size) -> Vec<Effect> {
        let size = size.within_limits();
        self.guarded(|screen, parts| {
            parts.emulator.resize(size.for_program());
            screen.filter.resize(size.for_program());
            screen.size = size;
            screen.kept = None;
        });
        self.finished(Effects::default())
    }

    /// The number of the update that the program hasn't finished. Until then
    /// the view stays as it was. After 150 ms with the same number, call
    /// [`Screen::end_update`], or a program could stop the view for good.
    pub fn open_update(&self) -> Option<u64> {
        let is_open = self.parts.is_some() && self.kept.is_some();
        is_open.then_some(self.updates)
    }

    pub fn end_update(&mut self) {
        if self.parts.is_some() {
            self.kept = None;
        }
    }

    /// After a crash in here, the next [`Screen::feed`] tells it.
    pub fn view(&mut self) -> View {
        if self.kept.is_none() {
            let size = self.size;
            if let Some(shown) = self.guarded(|_, parts| parts.shown(size)) {
                return shown.view;
            }
        }
        let kept = self.kept.as_ref();
        kept.map_or_else(|| View::blank(self.size), |kept| kept.view.clone())
    }

    /// How the program wants its input right now.
    pub fn modes(&self) -> Modes {
        self.parts.as_ref().map(Parts::modes).unwrap_or_default()
    }

    /// The bytes for a mouse at this place of the view, or `None` if the
    /// program doesn't want them.
    pub fn mouse(&self, input: MouseInput) -> Option<Vec<u8>> {
        let parts = self.parts.as_ref()?;
        let kept = self.kept.as_ref().map(|kept| kept.corner);
        let corner = kept.unwrap_or_else(|| parts.emulator.corner(self.size));
        let input = MouseInput {
            column: input.column.min(self.size.columns - 1) + corner.column,
            row: input.row.min(self.size.rows - 1) + corner.row,
            ..input
        };
        encode_mouse(input, parts.modes(), self.program_size())
    }

    /// Forgets what a program wants to get from the user: Kitty's protocol, the
    /// mouse, marks around pasted text and the like. Also a sequence without an
    /// end, which would swallow the next output. For the moment when a new
    /// program begins, and for a user whose terminal is left in a mess.
    pub fn reset_input(&mut self) {
        self.guarded(|screen, parts| {
            screen.filter = Filter::new(screen.program_size());
            parts.keyboard = Keyboard::default();
            parts.emulator.reset_input();
        });
    }

    /// How many lines are above the screen. The alternate screen has none.
    pub fn history_len(&self) -> usize {
        let parts = self.parts.as_ref();
        parts.map_or(0, |parts| parts.emulator.history_len())
    }

    /// The lines above the one with this number, as counted in [`View::first`].
    /// There may be fewer than asked for, because a page has a limit. Ask again
    /// from the first one that is there.
    pub fn history(&mut self, before: u64, count: usize) -> Page {
        let page = self.guarded(|_, parts| parts.emulator.history(before, count));
        page.unwrap_or_default()
    }

    /// A crash of the emulator must only end this one session.
    fn guarded<T>(&mut self, act: impl FnOnce(&mut Self, &mut Parts) -> T) -> Option<T> {
        let mut parts = self.parts.take()?;
        let result = catch_unwind(AssertUnwindSafe(|| act(self, &mut parts)));
        if let Ok(result) = result {
            self.parts = Some(parts);
            return Some(result);
        }
        self.crashed = true;
        let last = catch_unwind(AssertUnwindSafe(|| parts.shown(self.size)));
        self.kept = Some(last.unwrap_or_else(|_| Kept {
            view: View::blank(self.size),
            corner: Corner::default(),
        }));
        None
    }

    fn finished(&mut self, mut effects: Effects) -> Vec<Effect> {
        if std::mem::take(&mut self.crashed) {
            effects.broken();
        }
        effects.into_list()
    }
}

impl Parts {
    fn piece(&mut self, piece: Piece<'_>, effects: &mut Effects) {
        match piece {
            Piece::Safe(bytes) => self.emulator.feed(bytes, &self.colors, effects),
            Piece::Accent(accent) => self.emulator.accent(accent, &self.colors, effects),
            Piece::Order(order) => self.order(order, effects),
        }
    }

    fn steps(&mut self, steps: Option<Steps>, effects: &mut Effects) {
        for step in steps.into_iter().flatten() {
            match step {
                Step::Safe(bytes) => self.piece(Piece::Safe(&bytes), effects),
                Step::Accent(accent) => self.piece(Piece::Accent(accent), effects),
                Step::Order(order) => self.order(order, effects),
                Step::Answer(answer) => effects.answer(answer),
            }
        }
    }

    fn order(&mut self, order: Order, effects: &mut Effects) {
        let alternate = self.emulator.is_alternate();
        match order {
            Order::Reset => {
                self.emulator.reset();
                self.keyboard = Keyboard::default();
                self.report(Report::clear_all(), effects);
            }
            Order::Keyboard(KeyboardOrder::Tell) => {
                effects.answer(&answers::keyboard(&self.keyboard, alternate));
            }
            Order::Keyboard(order) => self.keyboard.change(alternate, order),
            Order::Link(address) => self.emulator.link(address.as_deref()),
            Order::Repeat { count, width } => {
                self.emulator.repeat(count, width, &self.colors, effects);
            }
            Order::TellVersion => effects.answer(answers::VERSION),
            Order::TellStatusSupport => effects.answer(answers::STATUS_SUPPORT),
            Order::Report(report) => self.report(report, effects),
            Order::Prompt if self.has_status => self.report(Report::clear_all(), effects),
            Order::Attention(text) => effects.attention(text),
            Order::Copy(text) => effects.copy(text),
            // The screen does the updates.
            Order::Prompt | Order::Update(_) | Order::TellUpdate => {}
        }
    }

    fn report(&mut self, report: Report, effects: &mut Effects) {
        if report.status != Status::Clear {
            self.has_status = true;
        } else if report.id.is_empty() {
            self.has_status = false;
        }
        effects.report(report);
    }

    fn modes(&self) -> Modes {
        let flags = self.keyboard.flags(self.emulator.is_alternate());
        self.emulator.modes(flags)
    }

    fn shown(&self, size: Size) -> Kept {
        let corner = self.emulator.corner(size);
        let (rows, links) = self.emulator.rows(corner, size);
        let view = View {
            size,
            first: self.emulator.first() + u64::from(corner.row),
            rows,
            links,
            cursor: self.emulator.cursor(corner),
            title: self.emulator.title().to_owned(),
            modes: self.modes(),
        };
        Kept { view, corner }
    }
}

#[cfg(test)]
mod tests;
