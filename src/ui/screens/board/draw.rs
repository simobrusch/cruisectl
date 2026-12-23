//! Draws the columns with their names, cards and what is hidden.

use std::borrow::Cow;
use std::cell::{Cell, OnceCell, RefCell};
use std::ops::Range;

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};

use super::card;
use super::columns::{Board, Column};
use super::cursor::Cursor;
use super::facts::Facts;
use super::window::window;
use crate::domain::BoardKind;
use crate::ui::screens::View;
use crate::ui::text::{clean, fit, width};

const WITH_BACKLOG: &str = "The stories of the backlog are in these columns too.";

/// The room in a window of 100 columns. With less there is one column.
const SIDE_BY_SIDE: u16 = 98;
const LEAST_COLUMN_WIDTH: u16 = 22;
const COLUMN_GAP: u16 = 2;
const NAME_GAP: usize = 4;
const CARD_GAP: usize = 1;
/// The edge of a card and the space after it.
const EDGE_WIDTH: u16 = 2;

/// What was visible in the last frame, so that the view stays calm.
#[derive(Default)]
pub(super) struct Scroll {
    first_column: Cell<usize>,
    /// The first visible card of each column.
    first_cards: RefCell<Vec<usize>>,
    /// The number of visible cards in the column with the cursor.
    page: Cell<usize>,
}

impl Scroll {
    pub fn half_page(&self) -> usize {
        (self.page.get() / 2).max(1)
    }

    fn first_card(&self, column: usize) -> usize {
        self.first_cards.borrow().get(column).copied().unwrap_or(0)
    }

    fn set_first_card(&self, column: usize, card: usize) {
        let mut cards = self.first_cards.borrow_mut();
        if cards.len() <= column {
            cards.resize(column + 1, 0);
        }
        cards[column] = card;
    }
}

pub(super) struct Painter<'a> {
    pub view: &'a View<'a>,
    pub board: &'a Board<'a>,
    /// Settled on this board.
    pub cursor: &'a Cursor,
    pub filter: &'a str,
    pub scroll: &'a Scroll,
    pub facts: Facts<'a>,
}

impl Painter<'_> {
    pub fn draw(&self, frame: &mut Frame, mut area: Rect) {
        if !self.filter.is_empty() {
            let text = fit(&format!("Filter: {}", self.filter), usize::from(area.width));
            let line = styled(text, self.view.theme.warning());
            frame.render_widget(line, take_top(&mut area));
        }
        if self.view.snapshot.board == BoardKind::ColumnsAndBacklog {
            let line = styled(WITH_BACKLOG, self.view.theme.dim());
            frame.render_widget(line, take_top(&mut area));
        }
        if area.width < SIDE_BY_SIDE {
            self.names(frame, &mut area);
            self.cards(frame, area, self.cursor.column);
        } else {
            self.columns(frame, area);
        }
    }

    /// As many columns beside each other as fit.
    fn columns(&self, frame: &mut Frame, mut area: Rect) {
        let fitting = (area.width + COLUMN_GAP) / (LEAST_COLUMN_WIDTH + COLUMN_GAP);
        let visible = self.visible_columns(|_| 1, 0, usize::from(fitting));
        self.hidden_columns(frame, &mut area, &visible);
        let places = Layout::horizontal(vec![Constraint::Fill(1); visible.len()])
            .spacing(COLUMN_GAP)
            .split(area);
        for (index, place) in visible.zip(places.iter()) {
            let mut place = *place;
            self.heading(frame, &mut place, index);
            self.cards(frame, place, index);
        }
    }

    fn visible_columns(
        &self,
        size: impl Fn(usize) -> usize,
        gap: usize,
        room: usize,
    ) -> Range<usize> {
        let first = self.scroll.first_column.get();
        let count = self.board.columns.len();
        let visible = window(count, size, gap, room, first, Some(self.cursor.column));
        self.scroll.first_column.set(visible.start);
        visible
    }

    /// The names of all columns in one line, above the only visible one.
    fn names(&self, frame: &mut Frame, area: &mut Rect) {
        let theme = self.view.theme;
        let room = usize::from(area.width);
        let label = |column: &Column| {
            let count = format!(" {}", self.count(column));
            let name = fit(&clean(column.name), room.saturating_sub(width(&count)));
            [name, count]
        };
        let labels: Vec<_> = self.board.columns.iter().map(label).collect();
        let sizes: Vec<usize> = labels.iter().map(|[a, b]| width(a) + width(b)).collect();
        let visible = self.visible_columns(|index| sizes[index], NAME_GAP, room);
        self.hidden_columns(frame, area, &visible);

        let (mut names, mut rule) = (Vec::new(), Vec::new());
        for index in visible {
            let [name, count] = labels[index].clone();
            let (name_style, symbol, line_style) = if index == self.cursor.column {
                (theme.title(), "━", theme.key())
            } else {
                (theme.dim(), "─", theme.dim())
            };
            names.push(Span::styled(name, name_style));
            names.push(Span::styled(count, theme.dim()));
            names.push(Span::raw(" ".repeat(NAME_GAP)));
            rule.push(Span::styled(symbol.repeat(sizes[index]), line_style));
            rule.push(Span::styled("─".repeat(NAME_GAP), theme.dim()));
        }
        rule.push(Span::styled("─".repeat(room), theme.dim()));
        frame.render_widget(Line::from(names), take_top(area));
        frame.render_widget(Line::from(rule), take_top(area));
    }

    /// The name of a column with a line below, which is thick at the cursor.
    fn heading(&self, frame: &mut Frame, area: &mut Rect, index: usize) {
        let theme = self.view.theme;
        let column = &self.board.columns[index];
        let [name, rule] = [take_top(area), take_top(area)];
        let count = self.count(column);
        let room = usize::from(name.width).saturating_sub(width(&count) + 1);
        let text = fit(&clean(column.name), room);
        frame.render_widget(styled(text, theme.title()), name);
        frame.render_widget(styled(count, theme.dim()).right_aligned(), name);
        let (symbol, style) = if index == self.cursor.column {
            ("━", theme.key())
        } else {
            ("─", theme.dim())
        };
        let line = symbol.repeat(usize::from(rule.width));
        frame.render_widget(styled(line, style), rule);
    }

    fn count(&self, column: &Column) -> String {
        if self.filter.is_empty() {
            column.total.to_string()
        } else {
            format!("{} of {}", column.cards.len(), column.total)
        }
    }

    /// Takes a line only if there is something to say.
    fn hidden_columns(&self, frame: &mut Frame, area: &mut Rect, visible: &Range<usize>) {
        let (left, right) = (visible.start, self.board.columns.len() - visible.end);
        if left + right == 0 {
            return;
        }
        let more = |count| match count {
            1 => "1 more column".to_string(),
            _ => format!("{count} more columns"),
        };
        let dim = self.view.theme.dim();
        let line = take_top(area);
        if left > 0 {
            let text = format!("← {}", more(left));
            frame.render_widget(styled(text, dim), line);
        }
        if right > 0 {
            let text = format!("{} →", more(right));
            frame.render_widget(styled(text, dim).right_aligned(), line);
        }
    }

    fn cards(&self, frame: &mut Frame, area: Rect, index: usize) {
        let column = &self.board.columns[index];
        if column.total == 0 {
            let text = styled("No cards", self.view.theme.dim());
            frame.render_widget(text, area);
        }
        let row = (index == self.cursor.column).then_some(self.cursor.row);
        let room = usize::from(area.width.saturating_sub(EDGE_WIDTH));
        let count = column.cards.len();
        // Only cards near the visible ones are made.
        let cards: Vec<OnceCell<Vec<Line>>> = vec![OnceCell::new(); count];
        let card = |index: usize| {
            cards[index].get_or_init(|| {
                let story = column.cards[index];
                let is_pending = self.view.snapshot.pending.contains(&story.key);
                card::lines(story, is_pending, &self.facts, self.view.theme, room)
            })
        };
        let size = |index| card(index).len();
        let height = usize::from(area.height);
        let first = self.scroll.first_card(index);
        let all = window(count, size, CARD_GAP, height, 0, None);
        let visible = if all.len() == count {
            all
        } else {
            // The last row says how many are hidden.
            window(count, size, CARD_GAP, height.saturating_sub(1), first, row)
        };
        self.scroll.set_first_card(index, visible.start);
        if row.is_some() {
            self.scroll.page.set(visible.len());
        }
        self.hidden_cards(frame, area, &visible, count);
        // A single card can be taller than the column.
        let has_count = visible.len() < count;
        let room = Rect {
            height: area.height.saturating_sub(u16::from(has_count)),
            ..area
        };
        let mut y = area.y;
        for index in visible {
            let lines = card(index);
            let height = cells(lines.len());
            let place = Rect { y, height, ..area }.intersection(room);
            self.card(frame, place, lines, row == Some(index));
            y += height + cells(CARD_GAP);
        }
    }

    fn card(&self, frame: &mut Frame, area: Rect, lines: &[Line], has_cursor: bool) {
        let theme = self.view.theme;
        for (row, line) in area.rows().zip(lines) {
            let mut text = row;
            text.x += EDGE_WIDTH;
            text.width = text.width.saturating_sub(EDGE_WIDTH);
            if has_cursor {
                // One plain block; colors would turn into a patchwork.
                let block = Rect {
                    x: row.x + 1,
                    width: row.width - 1,
                    ..row
                };
                frame.render_widget(styled("┃", theme.key()), row);
                frame.render_widget(line.to_string(), text);
                frame.buffer_mut().set_style(block, theme.selected());
            } else {
                frame.render_widget(styled("│", theme.dim()), row);
                frame.render_widget(line, text);
            }
        }
    }

    fn hidden_cards(&self, frame: &mut Frame, area: Rect, visible: &Range<usize>, total: usize) {
        let (above, below) = (visible.start, total - visible.end);
        let above = (above > 0).then(|| format!("↑ {above} above"));
        let below = (below > 0).then(|| format!("↓ {below} below"));
        let texts: Vec<String> = above.into_iter().chain(below).collect();
        if let (false, Some(row)) = (texts.is_empty(), area.rows().next_back()) {
            let line = styled(texts.join("   "), self.view.theme.dim());
            frame.render_widget(line, row);
        }
    }
}

/// A line that styles only its text. `Line::styled` would style the whole area.
fn styled(text: impl Into<Cow<'static, str>>, style: Style) -> Line<'static> {
    Line::from(Span::styled(text, style))
}

/// Cuts the first row off the area.
fn take_top(area: &mut Rect) -> Rect {
    let [top, rest] = Layout::vertical([Constraint::Length(1), Constraint::Fill(1)]).areas(*area);
    *area = rest;
    top
}

fn cells(count: usize) -> u16 {
    u16::try_from(count).unwrap_or(u16::MAX)
}
