//! Draws a list in groups, with aligned columns and one row per item.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::text::{Line, Span};

use super::list::{Entry, ListState};
use crate::ui::text::{clean, fit, pad, width, wrap};
use crate::ui::theme::Theme;

/// The start of a selected row. Other rows have spaces there.
const SELECTED: &str = "✓ ";
const INDENT: &str = "  ";
/// Titles keep at least this many columns before others are cut too.
const MIN_TITLE: usize = 20;
/// From this width on, the columns stand further apart.
const ROOMY: u16 = 100;

/// Entries under a heading.
pub struct Group<E> {
    pub name: String,
    /// What the heading says after the name.
    pub note: String,
    pub entries: Vec<E>,
    /// The line to show without entries.
    pub empty: &'static str,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Column {
    Left,
    Right,
    /// On the left, and cut before all others.
    Title,
}

pub struct Table<'a, E: Entry> {
    pub list: &'a ListState<E::Id>,
    pub groups: &'a [Group<E>],
    pub columns: &'a [Column],
    /// The text to show when there are no entries at all, instead of the
    /// groups.
    pub empty: Option<&'a str>,
    /// Whether the row under the cursor shows its full text on several lines.
    pub wraps: bool,
}

/// What all rows of a frame share.
struct Look<Id> {
    widths: Vec<usize>,
    gap: usize,
    current: Option<Id>,
    selected: Vec<Id>,
    theme: Theme,
}

enum Row<'a, E> {
    Blank,
    /// With how many entries the filter shows, if it hides some.
    Heading(&'a Group<E>, Option<usize>),
    Empty(&'static str),
    Entry(&'a E),
}

impl<E: Entry> Table<'_, E> {
    /// `cells` makes the cells of an entry, one per column, from clean text.
    pub fn draw(
        &self,
        frame: &mut Frame,
        area: Rect,
        theme: Theme,
        cells: impl Fn(&E) -> Vec<Span<'static>>,
    ) {
        self.list.update(self.entries());
        if let Some(text) = self.instead() {
            if !self.list.selected().is_empty() {
                draw_footer(frame, area, theme, self.list, false);
            }
            return frame.render_widget(fit(&text, usize::from(area.width)), area);
        }
        let look = self.look(area, theme, &cells);
        let rows = self.rows();
        let is_current = |row: &Row<E>| match row {
            Row::Entry(entry) => Some(entry.id()) == look.current,
            _ => false,
        };
        let cursor = rows.iter().position(is_current).unwrap_or(0);
        let lines_at_cursor = self.lines(&rows[cursor], &look, &cells);
        let extra = lines_at_cursor.len() - 1;
        let is_cut = rows.len() + extra > usize::from(area.height);
        let area = draw_footer(frame, area, theme, self.list, is_cut);
        let first = self.first_line(&rows, cursor, extra, usize::from(area.height));

        // Only the rows in view are worth making lines of.
        let above = rows[..cursor].iter().skip(first);
        let below = rows[cursor + 1..].iter();
        let one = |row: &Row<E>| self.lines(row, &look, &cells);
        let visible = above
            .flat_map(one)
            .chain(
                lines_at_cursor
                    .into_iter()
                    .skip(first.saturating_sub(cursor)),
            )
            .chain(below.flat_map(one));
        for (line, place) in visible.zip(area.rows()) {
            frame.render_widget(line, place);
        }
    }

    fn look(
        &self,
        area: Rect,
        theme: Theme,
        cells: impl Fn(&E) -> Vec<Span<'static>>,
    ) -> Look<E::Id> {
        let gap = if area.width >= ROOMY { 4 } else { 2 };
        let room = usize::from(area.width).saturating_sub(INDENT.len());
        // All entries count, so that nothing jumps while scrolling or filtering.
        let content = self.entries().map(cells);
        Look {
            widths: widths(self.columns, content, room, gap),
            gap,
            current: self.list.current(),
            selected: self.list.selected(),
            theme,
        }
    }

    /// One line, or several for a wrapped row under the cursor.
    fn lines(
        &self,
        row: &Row<E>,
        look: &Look<E::Id>,
        cells: impl Fn(&E) -> Vec<Span<'static>>,
    ) -> Vec<Line<'static>> {
        let entry = match row {
            Row::Blank => return vec![Line::default()],
            Row::Heading(group, shown) => return vec![heading(group, *shown, look.theme)],
            Row::Empty(text) => {
                let text = format!("{INDENT}{text}");
                return vec![Line::styled(text, look.theme.dim())];
            }
            Row::Entry(entry) => entry,
        };
        let id = entry.id();
        let is_selected = look.selected.contains(&id);
        let mark = if is_selected { SELECTED } else { INDENT };
        let mut cells = cells(entry);
        for ((cell, column), limit) in cells.iter_mut().zip(self.columns).zip(&look.widths) {
            if *column == Column::Title && width(&cell.content) > *limit {
                let short = entry.short_title(*limit);
                cell.content = short.map_or(cell.content.clone(), Into::into);
            }
        }
        if look.current.as_ref() != Some(&id) {
            return vec![self.line(mark, cells, look)];
        }
        let parts = if self.wraps {
            wrapped(cells, &look.widths)
        } else {
            vec![cells]
        };
        let marks = [mark].into_iter().chain(std::iter::repeat(INDENT));
        let lines = marks.zip(parts);
        lines
            .map(|(mark, cells)| highlighted(self.line(mark, cells, look), look.theme))
            .collect()
    }

    fn entries(&self) -> impl Iterator<Item = &E> {
        self.groups.iter().flat_map(|group| &group.entries)
    }

    /// The text to show instead of rows.
    fn instead(&self) -> Option<String> {
        let filter = self.list.filter();
        if filter.is_empty() {
            let empty = self.empty.filter(|_| self.entries().next().is_none());
            return empty.map(String::from);
        }
        let nothing = self.list.current().is_none();
        nothing.then(|| format!("Nothing matches \"{}\".", clean(filter)))
    }

    /// With a filter, groups without a match are left out.
    fn rows(&self) -> Vec<Row<'_, E>> {
        let is_filtered = !self.list.filter().is_empty();
        let mut rows = Vec::new();
        for group in self.groups {
            let entries = group.entries.iter().filter(|e| self.list.matches(*e));
            let entries: Vec<_> = entries.map(Row::Entry).collect();
            if entries.is_empty() && is_filtered {
                continue;
            }
            if !rows.is_empty() {
                rows.push(Row::Blank);
            }
            let shown = (entries.len() < group.entries.len()).then_some(entries.len());
            rows.push(Row::Heading(group, shown));
            if entries.is_empty() {
                rows.push(Row::Empty(group.empty));
            }
            rows.extend(entries);
        }
        rows
    }

    /// The first line in view. Brings the row under the cursor into view, with
    /// what stands above it, so that the first heading can be reached, and with
    /// the end of the list. The row takes `extra` lines more than others.
    fn first_line(&self, rows: &[Row<E>], cursor: usize, extra: usize, height: usize) -> usize {
        let is_entry = |row: &Row<E>| matches!(row, Row::Entry(_));
        let above = rows[..cursor].iter().rposition(is_entry);
        let start = above.map_or(0, |row| row + 1);
        let is_last = !rows.iter().skip(cursor + 1).any(is_entry);
        let end = if is_last { rows.len() } else { cursor + 1 };
        let see = start..end + extra;
        let cursor = cursor..cursor + 1 + extra;
        self.list.scroll(see, cursor, rows.len() + extra, height)
    }

    fn line(
        &self,
        mark: &'static str,
        cells: Vec<Span<'static>>,
        look: &Look<E::Id>,
    ) -> Line<'static> {
        let mut spans = vec![Span::raw(mark)];
        for ((cell, column), width) in cells.into_iter().zip(self.columns).zip(&look.widths) {
            // A column without any content needs no gap either.
            if *width == 0 {
                continue;
            }
            if spans.len() > 1 {
                spans.push(Span::raw(" ".repeat(look.gap)));
            }
            let text = match column {
                Column::Left | Column::Title => pad(&cell.content, *width),
                Column::Right => pad_left(&cell.content, *width),
            };
            spans.push(Span::styled(text, cell.style));
        }
        Line::from(spans)
    }
}

/// The cells of one row as those of several, with nothing cut.
fn wrapped(cells: Vec<Span<'static>>, widths: &[usize]) -> Vec<Vec<Span<'static>>> {
    let cells = cells.into_iter().zip(widths);
    let columns: Vec<Vec<String>> = cells
        .map(|(cell, limit)| {
            if width(&cell.content) <= *limit {
                vec![cell.content.into_owned()]
            } else {
                wrap(&cell.content, *limit)
            }
        })
        .collect();
    let height = columns.iter().map(Vec::len).max().unwrap_or(1);
    let part = |index: usize| {
        let texts = columns.iter().map(|lines| lines.get(index).cloned());
        texts
            .map(|text| Span::raw(text.unwrap_or_default()))
            .collect()
    };
    (0..height).map(part).collect()
}

/// Uses the last row, if there is something to say: how many are selected and
/// which filter is on, and on the right the position. Returns the rest.
pub fn draw_footer<Id: Clone + PartialEq>(
    frame: &mut Frame,
    area: Rect,
    theme: Theme,
    list: &ListState<Id>,
    is_cut: bool,
) -> Rect {
    let filter = list.filter();
    let selected = list.selected().len();
    if filter.is_empty() && selected == 0 && !is_cut {
        return area;
    }
    let [rest, last] = Layout::vertical([Constraint::Fill(1), Constraint::Length(1)]).areas(area);
    // A long filter may be cut, the number may not.
    let selected = (selected > 0).then(|| format!("{selected} selected"));
    let filter = (!filter.is_empty()).then(|| format!("Filter: {}", clean(filter)));
    let left: Vec<String> = selected.into_iter().chain(filter).collect();
    let position = list.position();
    let right = position.map_or(String::new(), |(at, all)| format!("{at} of {all}"));
    let room = usize::from(last.width).saturating_sub(width(&right) + 2);
    let left = fit(&left.join("   "), room);
    frame.render_widget(Line::styled(left, theme.active()), last);
    frame.render_widget(Line::styled(right, theme.dim()).right_aligned(), last);
    rest
}

fn heading<E>(group: &Group<E>, shown: Option<usize>, theme: Theme) -> Line<'static> {
    let shown = shown.map(|shown| format!("{shown} shown"));
    let notes = [Some(group.note.clone()), shown].into_iter().flatten();
    let notes: Vec<String> = notes.filter(|note| !note.is_empty()).collect();
    Line::from(vec![
        Span::styled(group.name.clone(), theme.title()),
        Span::styled(format!("  {}", notes.join(", ")), theme.dim()),
    ])
}

/// Colors under reversed text would make a patchwork of the row.
fn highlighted(line: Line<'static>, theme: Theme) -> Line<'static> {
    let texts = line.spans.into_iter().map(|span| Span::raw(span.content));
    Line::from_iter(texts).style(theme.selected())
}

fn pad_left(text: &str, columns: usize) -> String {
    let fitted = fit(text, columns);
    " ".repeat(columns.saturating_sub(width(&fitted))) + &fitted
}

/// As wide as the content, but together at most `room`. Titles give way first,
/// then whichever column is the widest.
fn widths(
    columns: &[Column],
    rows: impl Iterator<Item = Vec<Span<'static>>>,
    room: usize,
    gap: usize,
) -> Vec<usize> {
    let mut widths = vec![0; columns.len()];
    for row in rows {
        for (widest, cell) in widths.iter_mut().zip(row) {
            *widest = width(&cell.content).min(room).max(*widest);
        }
    }
    let used = widths.iter().filter(|width| **width > 0).count();
    let room = room.saturating_sub(gap * used.saturating_sub(1));
    while widths.iter().sum::<usize>() > room {
        let title = (0..widths.len())
            .find(|index| columns[*index] == Column::Title && widths[*index] > MIN_TITLE);
        let widest = title.or_else(|| (0..widths.len()).max_by_key(|index| widths[*index]));
        match widest {
            Some(index) if widths[index] > 1 => widths[index] -= 1,
            _ => break,
        }
    }
    widths
}
