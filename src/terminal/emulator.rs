//! The emulator, `alacritty_terminal`, and all that we know about its insides.
//!
//! Its view is never moved into the history: version 0.26 can crash when the
//! text scrolls meanwhile. We read the lines of the history directly.

mod budget;

use std::ops::Range;
use std::sync::mpsc::{Receiver, Sender, channel};

use alacritty_terminal::Term;
use alacritty_terminal::event::{Event, EventListener};
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::{Config, Osc52, TermMode};
use alacritty_terminal::vte::ansi::{CursorShape as RawShape, Processor, Rgb as RawRgb};

use budget::{EXTRA, LINK, OUTPUT_PER_EXTRA, bytes, max_lines};

use super::Size;
use super::answers::{Colors, Rgb, is_harmless};
use super::cells::read_row;
use super::effects::Effects;
use super::links::{Addresses, Links};
use super::rows::Row;
use super::view::{Cursor, CursorShape, Modes, MouseEvents, MouseFormat, Page};

/// Runs in a view. Even with a look of its own for each cell this is enough for
/// 400x100. The rows below lose their colors and links, never their text.
const MAX_RUNS: usize = 40_000;
/// For the rows of one page, as JSON.
const MAX_PAGE: usize = 3 * 1024 * 1024;

/// Per cell. The longest real ones are the flags of England, Scotland and Wales.
const MAX_ACCENTS: usize = 6;

/// For the history of a program, in bytes, if nobody says otherwise.
const MAX_HISTORY: usize = 64 * 1024 * 1024;

pub(super) struct Emulator {
    term: Term<Events>,
    parser: Processor,
    events: Receiver<Event>,
    links: Links,
    title: String,
    scrollback: usize,
    /// How many bytes the history may take.
    budget: usize,
    /// How many more it can have since it was counted.
    grown: usize,
    /// The most cells that a single step had to change.
    #[cfg(test)]
    pub(super) heaviest: usize,
    #[cfg(test)]
    is_broken: bool,
}

/// The first column and row that the user sees of the program's screen. They
/// are 0 unless the window is very small.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Corner {
    pub(super) column: u16,
    pub(super) row: u16,
}

/// Hands the events of the emulator to us.
struct Events(Sender<Event>);

impl EventListener for Events {
    fn send_event(&self, event: Event) {
        // Fails only when the emulator is about to go anyway.
        let _ = self.0.send(event);
    }
}

struct Cells(Size);

impl Dimensions for Cells {
    fn total_lines(&self) -> usize {
        self.screen_lines()
    }

    fn screen_lines(&self) -> usize {
        self.0.rows.into()
    }

    fn columns(&self) -> usize {
        self.0.columns.into()
    }
}

impl Emulator {
    pub(super) fn new(size: Size, scrollback: usize) -> Self {
        Self::with_budget(size, scrollback, MAX_HISTORY)
    }

    pub(super) fn with_budget(size: Size, scrollback: usize, budget: usize) -> Self {
        let (sender, events) = channel();
        let config = config(max_lines(size, scrollback, budget));
        Self {
            term: Term::new(config, &Cells(size), Events(sender)),
            parser: Processor::new(),
            events,
            links: Links::default(),
            title: String::new(),
            scrollback,
            budget,
            grown: 0,
            #[cfg(test)]
            heaviest: 0,
            #[cfg(test)]
            is_broken: false,
        }
    }

    pub(super) fn feed(&mut self, bytes: &[u8], colors: &Colors, effects: &mut Effects) {
        self.parser.advance(&mut self.term, bytes);
        self.grown += bytes.len() * EXTRA / OUTPUT_PER_EXTRA;
        while let Ok(event) = self.events.try_recv() {
            self.handle(event, colors, effects);
        }
    }

    fn handle(&mut self, event: Event, colors: &Colors, effects: &mut Effects) {
        match event {
            Event::PtyWrite(answer) if is_harmless(&answer) => effects.answer(&answer),
            Event::ColorRequest(index, answer) => {
                let changed = self.term.colors()[index];
                let ours = || colors.get(index).map(|Rgb(r, g, b)| RawRgb { r, g, b });
                if let Some(color) = changed.or_else(ours) {
                    effects.answer(&answer(color));
                }
            }
            Event::Title(title) => self.title = title,
            Event::ResetTitle => self.title.clear(),
            Event::Bell => effects.bell(),
            _ => {}
        }
    }

    /// Drops the oldest lines if the history takes too much. It is only counted
    /// after enough output, because that means going through all of it.
    pub(super) fn trim_history(&mut self) {
        if self.grown < self.budget / 8 || self.is_alternate() {
            return;
        }
        self.grown = 0;
        let mut left = self.budget;
        let grid = self.term.grid();
        let all = self.history_len();
        let kept = (1..=all).take_while(|line| {
            let line = Line(-i32::try_from(*line).unwrap_or(i32::MAX));
            let bytes = bytes(&grid[line][..]);
            let fits = bytes <= left;
            left = left.saturating_sub(bytes);
            fits
        });
        let kept = kept.count();
        if kept < all {
            let limit = self.max_lines();
            let grid = self.term.grid_mut();
            grid.update_history(kept);
            grid.truncate();
            grid.update_history(limit);
        }
    }

    pub(super) fn set_budget(&mut self, budget: usize) {
        self.budget = budget;
        self.term.set_options(config(self.max_lines()));
        self.grown = budget;
        self.trim_history();
    }

    fn max_lines(&self) -> usize {
        let size = Size {
            columns: u16::try_from(self.term.columns()).unwrap_or(u16::MAX),
            rows: 0,
        };
        max_lines(size, self.scrollback, self.budget)
    }

    /// Puts an accent on the character before the cursor, if there is room.
    /// Without a limit, one cell could take all the memory.
    pub(super) fn accent(&mut self, accent: char, colors: &Colors, effects: &mut Effects) {
        let grid = self.term.grid();
        let line = &grid[grid.cursor.point.line];
        let mut column = grid.cursor.point.column;
        if !grid.cursor.input_needs_wrap {
            column = Column(column.saturating_sub(1));
        }
        if line[column].flags.contains(Flags::WIDE_CHAR_SPACER) {
            column = Column(column.saturating_sub(1));
        }
        if line[column].zerowidth().map_or(0, <[_]>::len) < MAX_ACCENTS {
            self.grown += EXTRA;
            self.feed(accent.encode_utf8(&mut [0; 4]).as_bytes(), colors, effects);
        }
    }

    /// Prints a character of this width again, at most up to the end of the line.
    pub(super) fn repeat(
        &mut self,
        count: usize,
        width: usize,
        colors: &Colors,
        effects: &mut Effects,
    ) {
        let cursor = &self.term.grid().cursor;
        let rest = if cursor.input_needs_wrap {
            0
        } else {
            self.term.columns() - cursor.point.column.0
        };
        let count = count.min(rest / width.max(1));
        if count == 0 {
            return;
        }
        // Else each character would move the rest of the line again.
        let is_inserting = self.term.mode().contains(TermMode::INSERT);
        if is_inserting {
            let room = format!("\x1b[{}@\x1b[4l", count * width);
            self.feed(room.as_bytes(), colors, effects);
        }
        #[cfg(test)]
        {
            let moves = self.term.mode().contains(TermMode::INSERT);
            let each = if moves { rest } else { width };
            self.heaviest = self.heaviest.max(count * each);
        }
        self.feed(format!("\x1b[{count}b").as_bytes(), colors, effects);
        if is_inserting {
            self.feed(b"\x1b[4h", colors, effects);
        }
    }

    pub(super) fn link(&mut self, address: Option<&str>) {
        let sequence = match address.and_then(|address| self.links.number(address)) {
            Some(number) => format!("\x1b]8;id={number};{number}\x1b\\"),
            None => "\x1b]8;;\x1b\\".to_owned(),
        };
        self.parser.advance(&mut self.term, sequence.as_bytes());
        self.grown += LINK;
    }

    pub(super) fn reset(&mut self) {
        self.parser.advance(&mut self.term, b"\x1bc");
        // The emulator forgets its title without telling.
        self.title.clear();
        self.links.forget_all();
    }

    pub(super) fn resize(&mut self, size: Size) {
        // The rows get longer first, so there have to be fewer already.
        let limit = max_lines(size, self.scrollback, self.budget);
        self.term.set_options(config(limit.min(self.max_lines())));
        self.term.resize(Cells(size));
        self.term.set_options(config(limit));
        self.grown = self.budget;
        self.trim_history();
    }

    /// Everything that changes what a program gets from the user.
    pub(super) fn reset_input(&mut self) {
        let modes = b"\x1b[?1;9;1000;1002;1003;1004;1005;1006;1015;2004l\x1b[?1007h\x1b[20l\x1b>";
        self.parser.advance(&mut self.term, modes);
    }

    pub(super) fn title(&self) -> &str {
        &self.title
    }

    pub(super) fn is_alternate(&self) -> bool {
        self.term.mode().contains(TermMode::ALT_SCREEN)
    }

    /// For the test of a crash while the rows are read.
    #[cfg(test)]
    pub(super) fn break_down(&mut self) {
        self.is_broken = true;
    }

    /// Where the user has to look to see the cursor.
    pub(super) fn corner(&self, size: Size) -> Corner {
        let point = self.term.grid().cursor.point;
        let row = u16::try_from(point.line.0).unwrap_or(0);
        let column = u16::try_from(point.column.0).unwrap_or(0);
        Corner {
            column: (column + 1).saturating_sub(size.columns),
            row: (row + 1).saturating_sub(size.rows),
        }
    }

    pub(super) fn rows(&self, corner: Corner, size: Size) -> (Vec<Row>, Addresses) {
        let end = usize::from(corner.column + size.columns).min(self.term.columns());
        let columns = usize::from(corner.column)..end;
        let mut runs = 0;
        let mut rows = Vec::with_capacity(size.rows.into());
        for line in corner.row..corner.row + size.rows {
            let row = self.row(line.into(), columns.clone()).unwrap_or_default();
            let is_too_much = runs + row.runs.len() > MAX_RUNS;
            let row = if is_too_much { row.plain() } else { row };
            runs += row.runs.len();
            rows.push(row);
        }
        let links = self.links.of(&rows);
        (rows, links)
    }

    pub(super) fn history_len(&self) -> usize {
        self.term.history_size()
    }

    pub(super) fn history(&self, from: usize, count: usize) -> Page {
        let end = from.saturating_add(count).min(self.history_len());
        let mut rows = Vec::new();
        let mut size = 0;
        for line in from..end {
            let number = i32::try_from(line).unwrap_or(i32::MAX);
            let Some(row) = self.row(-1 - number, 0..self.term.columns()) else {
                break;
            };
            size += row.size();
            if size > MAX_PAGE && !rows.is_empty() {
                break;
            }
            rows.push(row);
        }
        rows.reverse();
        Page {
            more: from.saturating_add(rows.len()) < self.history_len(),
            links: self.links.of(&rows),
            rows,
        }
    }

    /// Lines above the screen have negative numbers.
    fn row(&self, line: i32, columns: Range<usize>) -> Option<Row> {
        #[cfg(test)]
        assert!(!self.is_broken, "a crash for a test");
        let grid = self.term.grid();
        let line = Line(line);
        let exists = (grid.topmost_line()..=grid.bottommost_line()).contains(&line);
        exists.then(|| read_row(&grid[line][..][columns], self.term.colors(), &self.links))
    }

    pub(super) fn cursor(&self, corner: Corner) -> Cursor {
        let point = self.term.grid().cursor.point;
        let style = self.term.cursor_style();
        let shape = match style.shape {
            RawShape::Underline => CursorShape::Underline,
            RawShape::Beam => CursorShape::Bar,
            RawShape::Block | RawShape::HollowBlock | RawShape::Hidden => CursorShape::Block,
        };
        Cursor {
            row: u16::try_from(point.line.0).unwrap_or(0) - corner.row,
            column: u16::try_from(point.column.0).unwrap_or(0) - corner.column,
            shape,
            blinks: style.blinking,
            visible: self.term.mode().contains(TermMode::SHOW_CURSOR),
        }
    }

    pub(super) fn modes(&self, keyboard: u8) -> Modes {
        let has = |mode| self.term.mode().contains(mode);
        Modes {
            application_cursor: has(TermMode::APP_CURSOR),
            application_keypad: has(TermMode::APP_KEYPAD),
            new_line: has(TermMode::LINE_FEED_NEW_LINE),
            paste_marks: has(TermMode::BRACKETED_PASTE),
            focus: has(TermMode::FOCUS_IN_OUT),
            alternate_screen: has(TermMode::ALT_SCREEN),
            wheel_as_arrows: has(TermMode::ALTERNATE_SCROLL),
            mouse: if has(TermMode::MOUSE_MOTION) {
                MouseEvents::All
            } else if has(TermMode::MOUSE_DRAG) {
                MouseEvents::ClicksAndDrags
            } else if has(TermMode::MOUSE_REPORT_CLICK) {
                MouseEvents::Clicks
            } else {
                MouseEvents::None
            },
            mouse_format: if has(TermMode::SGR_MOUSE) {
                MouseFormat::Digits
            } else if has(TermMode::UTF8_MOUSE) {
                MouseFormat::Characters
            } else {
                MouseFormat::Bytes
            },
            keyboard,
        }
    }
}

fn config(lines: usize) -> Config {
    Config {
        scrolling_history: lines,
        kitty_keyboard: false,
        osc52: Osc52::Disabled,
        ..Config::default()
    }
}

#[cfg(test)]
mod tests;
