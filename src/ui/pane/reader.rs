//! Reading in what a program wrote: a cursor, a selection and a search in the
//! text of one moment.

use super::cells::{cell_at, cells, find, text_between};
use super::past::{Line, Past};
use crate::protocol::HISTORY_PAGE;
use crate::terminal::{Page, Size, View};
use crate::ui::Cmd;

/// A place in the text. Its order is that of the text.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Place {
    pub line: usize,
    pub column: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unit {
    Characters,
    Lines,
}

/// Where the user wants to go in lines that aren't there yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Goal {
    Top,
    /// The next match above this line.
    Match(usize),
}

#[derive(Debug)]
pub struct Reader {
    past: Past,
    /// The first line in view.
    top: usize,
    cursor: Place,
    /// Where the selection began.
    anchor: Option<(Place, Unit)>,
    goal: Option<Goal>,
    /// Where the cursor was before the search that is being typed.
    search_start: Option<Place>,
    /// That of the program. A pane can be smaller.
    size: Size,
}

/// What a command did.
#[derive(Debug, PartialEq, Eq)]
pub enum Did {
    Moved,
    /// To tell the user.
    Said(&'static str),
    /// The user wants to see the newest again.
    Left,
    /// It has no use here.
    Nothing,
}

const NO_OLDER: &str = "There is no older match.";
const NO_NEWER: &str = "There is no newer match.";
const NO_SEARCH: &str = "No search is on.";

impl Reader {
    /// The cursor begins where the one of the program is.
    pub fn new(view: &View) -> Self {
        let past = Past::of(view);
        let last = past.lines().len().saturating_sub(1);
        let cursor = Place {
            line: usize::from(view.cursor.row).min(last),
            column: view.cursor.column,
        };
        Self {
            past,
            top: 0,
            cursor,
            anchor: None,
            goal: None,
            search_start: None,
            size: view.size,
        }
    }

    pub fn past(&mut self) -> &mut Past {
        &mut self.past
    }

    pub fn cursor(&self) -> Place {
        self.cursor
    }

    /// The column and the row of the cursor on the screen.
    pub fn cursor_in_view(&self) -> (u16, u16) {
        let row = self.cursor.line.saturating_sub(self.top);
        (self.cursor.column, u16::try_from(row).unwrap_or(u16::MAX))
    }

    pub fn size(&self) -> Size {
        self.size
    }

    pub fn has_selection(&self) -> bool {
        self.anchor.is_some()
    }

    /// Whether it still looks for something above.
    pub fn is_searching(&self) -> bool {
        self.goal.is_some()
    }

    /// How many lines are below the view.
    pub fn below(&self) -> usize {
        self.last_top() - self.top
    }

    /// The lines in view, each with its number.
    pub fn visible(&self) -> impl Iterator<Item = (usize, &Line)> {
        let lines = self.past.lines().iter().enumerate();
        lines.skip(self.top).take(self.size.rows.into())
    }

    pub fn line(&self, number: usize) -> Option<&Line> {
        self.past.lines().get(number)
    }

    /// The place under a point of the view.
    pub fn place_at(&self, column: u16, row: u16) -> Place {
        let line = self.top + usize::from(row);
        self.settled(Place { line, column })
    }

    /// The number of the line, as the engine counts them.
    pub fn number_of(&self, line: usize) -> u64 {
        self.past.first().saturating_add(line as u64)
    }

    /// Where the line with this number is, if it is there.
    pub fn place_of(&self, number: u64, column: u16) -> Option<Place> {
        let line = usize::try_from(number.checked_sub(self.past.first())?).ok()?;
        self.line(line).map(|_| Place { line, column })
    }

    /// The lines above are nearly in view, or something is looked for there.
    pub fn wants_more(&self) -> bool {
        self.past.has_more() && (self.goal.is_some() || self.top < HISTORY_PAGE / 4)
    }

    /// Takes older lines. Returns what to tell the user.
    pub fn take(&mut self, before: u64, page: Page, search: &str) -> Option<&'static str> {
        if let Some(new) = self.past.take(before, page) {
            self.top += new;
            self.cursor.line += new;
            if let Some((anchor, _)) = &mut self.anchor {
                anchor.line += new;
            }
            if let Some(start) = &mut self.search_start {
                start.line += new;
            }
            if let Some(Goal::Match(line)) = &mut self.goal {
                *line += new;
            }
        }
        self.follow_goal(search)
    }

    fn follow_goal(&mut self, search: &str) -> Option<&'static str> {
        match self.goal? {
            Goal::Top if self.past.has_more() => None,
            Goal::Top => {
                self.goal = None;
                self.go_to(Place::default());
                None
            }
            Goal::Match(before) => {
                let from = Place {
                    line: before,
                    column: 0,
                };
                if let Some(place) = self.match_before(from, search) {
                    self.goal = None;
                    self.go_to(place);
                    return None;
                }
                if self.past.has_more() {
                    return None;
                }
                self.goal = None;
                Some(NO_OLDER)
            }
        }
    }

    fn last_top(&self) -> usize {
        let rows = usize::from(self.size.rows);
        self.past.lines().len().saturating_sub(rows)
    }

    /// The same place, or the nearest one that is there. The column can be
    /// behind the text, but not inside of a wide character.
    fn settled(&self, place: Place) -> Place {
        let line = place.line.min(self.past.lines().len().saturating_sub(1));
        let column = place.column.min(self.size.columns.saturating_sub(1));
        let row = self.line(line).map(|line| &line.row);
        let cell = row.and_then(|row| cell_at(row, column));
        Place {
            line,
            column: cell.map_or(column, |cell| cell.column),
        }
    }

    /// Puts the cursor there and brings it into view.
    pub fn go_to(&mut self, place: Place) {
        self.cursor = self.settled(place);
        let rows = usize::from(self.size.rows).max(1);
        let first = (self.cursor.line + 1).saturating_sub(rows);
        self.top = self.top.clamp(first, self.cursor.line);
    }

    /// Scrolls down, or up if negative. The cursor stays in view.
    pub fn scroll(&mut self, lines: isize) {
        self.goal = None;
        self.top = self.top.saturating_add_signed(lines).min(self.last_top());
        let last = self.top + usize::from(self.size.rows).saturating_sub(1);
        self.cursor.line = self.cursor.line.clamp(self.top, last);
        self.cursor = self.settled(self.cursor);
    }

    pub fn on_cmd(&mut self, cmd: Cmd, search: &str) -> Did {
        self.goal = None;
        let Place { line, column } = self.cursor;
        let to = |line, column| Place { line, column };
        let half = usize::from(self.size.rows / 2).max(1);
        match cmd {
            Cmd::MoveDown => self.go_to(to(line + 1, column)),
            Cmd::MoveUp => self.go_to(to(line.saturating_sub(1), column)),
            Cmd::MoveLeft => self.go_to(to(line, column.saturating_sub(1))),
            Cmd::MoveRight => self.go_to(to(line, self.after(self.cursor))),
            Cmd::HalfDown | Cmd::HalfUp => {
                let half = half.cast_signed();
                let lines = if cmd == Cmd::HalfDown { half } else { -half };
                self.scroll(lines);
                self.go_to(to(line.saturating_add_signed(lines), column));
            }
            Cmd::Top => {
                self.goal = Some(Goal::Top);
                self.follow_goal(search);
            }
            Cmd::Bottom => return Did::Left,
            Cmd::Select => self.toggle(Unit::Characters),
            Cmd::SelectLines => self.toggle(Unit::Lines),
            Cmd::NextMatch | Cmd::PreviousMatch if search.is_empty() => {
                return Did::Said(NO_SEARCH);
            }
            Cmd::NextMatch => return self.go_to_newer(search),
            Cmd::PreviousMatch => return self.go_to_older(search),
            _ => return Did::Nothing,
        }
        Did::Moved
    }

    /// The column behind the character at the place.
    fn after(&self, place: Place) -> u16 {
        let row = self.line(place.line).map(|line| &line.row);
        let cell = row.and_then(|row| cell_at(row, place.column));
        cell.map_or(place.column + 1, |cell| cell.column + cell.width)
    }

    fn go_to_newer(&mut self, search: &str) -> Did {
        match self.match_after(self.cursor, search) {
            Some(place) => {
                self.go_to(place);
                Did::Moved
            }
            None => Did::Said(NO_NEWER),
        }
    }

    fn go_to_older(&mut self, search: &str) -> Did {
        if let Some(place) = self.match_before(self.cursor, search) {
            self.go_to(place);
            return Did::Moved;
        }
        if !self.past.has_more() {
            return Did::Said(NO_OLDER);
        }
        self.goal = Some(Goal::Match(0));
        Did::Moved
    }

    /// While the user types a search: the newest match up to where it began, or
    /// else the next one below, or else one in the lines that aren't here yet.
    pub fn look_for(&mut self, search: &str) {
        self.goal = None;
        let start = *self.search_start.get_or_insert(self.cursor);
        let behind = Place {
            column: u16::MAX,
            ..start
        };
        let found = self.match_before(behind, search);
        let found = found.or_else(|| self.match_after(start, search));
        match found {
            Some(place) => self.go_to(place),
            None if !search.is_empty() && self.past.has_more() => {
                self.goal = Some(Goal::Match(0));
            }
            None => self.go_to(start),
        }
    }

    /// The next search begins at the cursor.
    pub fn keep_search(&mut self) {
        self.search_start = None;
    }

    fn matches(&self, line: usize, search: &str) -> impl DoubleEndedIterator<Item = Place> + use<> {
        let found = self.line(line).map(|line| find(&line.row, search));
        let places = found.unwrap_or_default().into_iter();
        places.map(move |(column, _)| Place { line, column })
    }

    fn match_before(&self, place: Place, search: &str) -> Option<Place> {
        let lines = (0..=place.line).rev();
        let mut found = lines.flat_map(|line| self.matches(line, search).rev());
        found.find(|found| *found < place)
    }

    fn match_after(&self, place: Place, search: &str) -> Option<Place> {
        let lines = place.line..self.past.lines().len();
        let mut found = lines.flat_map(|line| self.matches(line, search));
        found.find(|found| *found > place)
    }

    fn toggle(&mut self, unit: Unit) {
        self.anchor = match self.anchor {
            Some((_, before)) if before == unit => None,
            Some((place, _)) => Some((place, unit)),
            None => Some((self.cursor, unit)),
        };
    }

    /// Selects from one place to another, as the mouse does.
    pub fn select(&mut self, from: Place, to: Place) {
        self.anchor = Some((from, Unit::Characters));
        self.go_to(to);
    }

    pub fn clear_selection(&mut self) {
        self.anchor = None;
    }

    /// The first and the last selected column of a line.
    pub fn selected_in(&self, line: usize) -> Option<(u16, u16)> {
        let (anchor, unit) = self.anchor?;
        let first = anchor.min(self.cursor);
        let last = anchor.max(self.cursor);
        if !(first.line..=last.line).contains(&line) {
            return None;
        }
        if unit == Unit::Lines {
            return Some((0, u16::MAX));
        }
        let start = if line == first.line { first.column } else { 0 };
        let end = if line == last.line {
            self.after(last).saturating_sub(1)
        } else {
            u16::MAX
        };
        Some((start, end))
    }

    /// The selected text, or else the line of the cursor. A line that only
    /// continues because the window is narrow stays one line.
    pub fn copied(&self) -> String {
        let lines = match self.anchor {
            Some((anchor, _)) => {
                anchor.line.min(self.cursor.line)..=anchor.line.max(self.cursor.line)
            }
            None => self.cursor.line..=self.cursor.line,
        };
        let last = *lines.end();
        let mut text = String::new();
        for number in lines {
            let Some(line) = self.line(number) else {
                continue;
            };
            let (start, end) = self.selected_in(number).unwrap_or((0, u16::MAX));
            let part = text_between(&line.row, start, end);
            let goes_on = line.row.wraps && number < last;
            text.push_str(if goes_on { &part } else { part.trim_end() });
            if goes_on && end >= line.row.width() {
                text.push_str(&" ".repeat(self.spaces_before_wrap(number)));
            }
            if !goes_on && number < last {
                text.push('\n');
            }
        }
        text
    }

    /// A row comes without the spaces at its end. If the text goes on below, they
    /// belong to it, but not the one column where a wide character had no room.
    fn spaces_before_wrap(&self, number: usize) -> usize {
        let lines = self.line(number).zip(self.line(number + 1));
        let Some((line, next)) = lines else {
            return 0;
        };
        let missing = self.size.columns.saturating_sub(line.row.width());
        let is_wide = cell_at(&next.row, 0).is_some_and(|cell| cell.width == 2);
        if missing == 1 && is_wide {
            return 0;
        }
        missing.into()
    }

    /// The address of the link at a place.
    pub fn link_at(&self, place: Place) -> Option<&str> {
        let line = self.line(place.line)?;
        let link = cell_at(&line.row, place.column)?.link?;
        line.address(link)
    }

    /// The first link of the line, for a cursor beside it.
    pub fn link_in(&self, line: usize) -> Option<&str> {
        let line = self.line(line)?;
        let link = cells(&line.row).find_map(|cell| cell.link)?;
        line.address(link)
    }
}

#[cfg(test)]
mod tests;
