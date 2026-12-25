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
use super::dragging::Rules;
use super::facts::Facts;
use super::window::window;
use crate::domain::{BoardKind, ItemRef, StoryKey};
use crate::ui::hits::{Pane, Spot, Target};
use crate::ui::screens::View;
use crate::ui::text::{clean, fit, width};
use crate::ui::unsaved::{is_saving, key_text};

const WITH_BACKLOG: &str = "Stories of a backlog may be in these columns too.";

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
    /// Whether the wheel was turned over the column with the cursor, and the
    /// row that the cursor went to so that it stays in view.
    is_turned: Cell<bool>,
    dragged: Cell<Option<usize>>,
}

impl Scroll {
    pub fn half_page(&self) -> usize {
        (self.page.get() / 2).max(1)
    }

    /// Scrolls by one card with the next frame.
    pub fn turn_wheel(&self, column: usize, step: isize, has_cursor: bool) {
        let first = self.first_card(column).saturating_add_signed(step);
        self.set_first_card(column, first);
        self.is_turned.set(self.is_turned.get() || has_cursor);
    }

    pub fn take_dragged(&self) -> Option<usize> {
        self.dragged.take()
    }

    /// The row of the cursor among the visible ones.
    fn drag(&self, row: usize, visible: &Range<usize>) -> usize {
        let last = visible.end.saturating_sub(1).max(visible.start);
        let dragged = row.clamp(visible.start, last);
        self.dragged.set(Some(dragged));
        dragged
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
    /// Filled by drawing.
    pub rules: Rules,
}

impl Painter<'_> {
    pub fn draw(&self, frame: &mut Frame, mut area: Rect) {
        if !self.filter.is_empty() {
            let text = fit(&format!("Filter: {}", self.filter), usize::from(area.width));
            let line = styled(text, self.view.theme.warning());
            frame.render_widget(line, take_top(&mut area));
        }
        if self.view.snapshot.board == BoardKind::Unclear {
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
            self.view
                .hits
                .add(place, Target::Spot(Spot::Column(self.board.id(index))));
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
        let parts = visible.clone().flat_map(|index| {
            let column = Target::Spot(Spot::Column(self.board.id(index)));
            [(sizes[index], Some(column)), (NAME_GAP, None)]
        });
        let parts: Vec<_> = parts.collect();
        for row in area.rows().take(2) {
            self.view.hits.add_row(row, parts.clone());
        }
        let mut place = Rect {
            y: area.y + 1,
            ..*area
        };
        for index in visible {
            place.width = cells(sizes[index]);
            self.add_rule(index, place.intersection(*area));
            place.x += place.width + cells(NAME_GAP);
            let [name, count] = labels[index].clone();
            let (name_style, symbol, line_style) = if index == self.cursor.column {
                (theme.title(), "━", theme.key())
            } else {
                (theme.dim(), "─", theme.dim())
            };
            names.push(Span::styled(name, name_style));
            names.push(Span::styled(count, self.count_style(index)));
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
        let style = self.count_style(index);
        frame.render_widget(styled(count, style).right_aligned(), name);
        let (symbol, style) = if index == self.cursor.column {
            ("━", theme.key())
        } else {
            ("─", theme.dim())
        };
        let line = symbol.repeat(usize::from(rule.width));
        frame.render_widget(styled(line, style), rule);
        self.add_rule(index, rule);
    }

    fn add_rule(&self, index: usize, rule: Rect) {
        self.rules.borrow_mut().push((index, rule));
    }

    /// Such as `3`, `3/4` with a limit, or `! 5/4` beyond it.
    fn count(&self, column: &Column) -> String {
        let of = |found: usize| match self.filter {
            "" => String::new(),
            _ => format!("{found} of "),
        };
        let shown = of(column.found);
        let counted = column.counted;
        match (column.missed(), column.limits.most) {
            (Some(least), _) => format!("! {shown}{counted} (min {least})"),
            (None, Some(most)) => {
                let mark = if column.is_over() { "! " } else { "" };
                format!("{mark}{shown}{counted}/{most}")
            }
            (None, None) => format!("{}{}", of(column.cards.len()), column.total),
        }
    }

    fn count_style(&self, index: usize) -> Style {
        let column = &self.board.columns[index];
        if column.is_over() || column.missed().is_some() {
            self.view.theme.warning()
        } else {
            self.view.theme.dim()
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
            let next = Spot::Column(self.board.id(visible.start - 1)).near();
            let part = (width(&text), Some(Target::Spot(next)));
            self.view.hits.add_row(line, [part]);
            let hint = Rect {
                width: cells(width(&text)),
                ..line
            };
            self.add_rule(visible.start - 1, hint);
            frame.render_widget(styled(text, dim), line);
        }
        if right > 0 {
            let text = format!("{} →", more(right));
            let next = Spot::Column(self.board.id(visible.end)).near();
            let before = usize::from(line.width).saturating_sub(width(&text));
            let part = (width(&text), Some(Target::Spot(next)));
            self.view.hits.add_row(line, [(before, None), part]);
            let hint = Rect {
                x: line.x + cells(before),
                width: line.width - cells(before),
                ..line
            };
            self.add_rule(visible.end, hint);
            frame.render_widget(styled(text, dim).right_aligned(), line);
        }
    }

    fn cards(&self, frame: &mut Frame, area: Rect, index: usize) {
        let column = &self.board.columns[index];
        let id = self.board.id(index);
        self.view
            .hits
            .add(area, Target::Pane(Pane::Column(id.clone())));
        self.view.hits.add(area, Target::Spot(Spot::Column(id)));
        if column.total == 0 {
            let text = styled("No cards", self.view.theme.dim());
            frame.render_widget(text, area);
        }
        let mut row = (index == self.cursor.column).then_some(self.cursor.row);
        let is_turned = row.is_some() && self.scroll.is_turned.take();
        let room = usize::from(area.width.saturating_sub(EDGE_WIDTH));
        let count = column.cards.len();
        // Only cards near the visible ones are made.
        let cards: Vec<OnceCell<Vec<Line>>> = vec![OnceCell::new(); count];
        let card = |index: usize| {
            cards[index].get_or_init(|| {
                let story = column.cards[index];
                let snapshot = self.view.snapshot;
                let is_pending = is_saving(&story.key, snapshot);
                let is_pending = is_pending || snapshot.pending.contains(&story.key);
                let key = key_text(&story.key, snapshot);
                card::lines(story, key, is_pending, &self.facts, self.view.theme, room)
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
            let wanted = row.filter(|_| !is_turned);
            window(
                count,
                size,
                CARD_GAP,
                height.saturating_sub(1),
                first,
                wanted,
            )
        };
        if let Some(row) = row.as_mut().filter(|_| is_turned) {
            *row = self.scroll.drag(*row, &visible);
        }
        self.scroll.set_first_card(index, visible.start);
        if row.is_some() {
            self.scroll.page.set(visible.len());
        }
        self.hidden_cards(frame, area, &visible, column);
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
            self.view.hits.add(place, on_card(&column.cards[index].key));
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

    /// Says how many there are, and leads to the nearest one of them.
    fn hidden_cards(&self, frame: &mut Frame, area: Rect, visible: &Range<usize>, column: &Column) {
        let (above, below) = (visible.start, column.cards.len() - visible.end);
        let near = |index: usize| {
            let story = ItemRef::Story(column.cards[index].key.clone());
            Target::Spot(Spot::Item(story).near())
        };
        let Some(row) = area.rows().next_back() else {
            return;
        };
        let (hits, dim) = (self.view.hits, self.view.theme.dim());
        // Each has its own side, so that neither comes to lie under a pointer
        // that was on the other one.
        if below > 0 {
            let text = format!("↓ {below} below");
            let before = usize::from(row.width).saturating_sub(width(&text));
            let part = (width(&text), Some(near(visible.end)));
            hits.add_row(row, [(before, None), part]);
            frame.render_widget(styled(text, dim).right_aligned(), row);
        }
        if above > 0 {
            let text = format!("↑ {above} above");
            hits.add_row(row, [(width(&text), Some(near(above - 1)))]);
            frame.render_widget(styled(text, dim), row);
        }
    }
}

fn on_card(key: &StoryKey) -> Target {
    Target::item(ItemRef::Story(key.clone()))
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
