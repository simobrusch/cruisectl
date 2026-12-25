//! A long text with a cursor and a search, as the user last saw it.

use std::cell::RefCell;
use std::rc::Rc;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::Frame;
use ratatui::layout::{Position, Rect};
use ratatui::text::{Line, Span};

use super::text::Text;
use crate::ui::Cmd;
use crate::ui::hits::{Hits, Target};
use crate::ui::screens::detail::doc::Doc;
use crate::ui::screens::detail::frame::with_margin;
use crate::ui::screens::detail::pager::Pager;
use crate::ui::screens::detail::search::{Match, find, starts};
use crate::ui::screens::prompt::input::Input;
use crate::ui::text::{clean, fit, width};
use crate::ui::theme::Theme;

const GAP: &str = "   ";

type Found = (String, Rc<Vec<Match>>);

#[derive(Debug)]
pub struct Page<K> {
    pager: Pager,
    search: String,
    typing: Option<Typing>,
    /// The rows, and what they were made from. Keys and clicks mean these.
    drawn: RefCell<Option<(K, Rc<Text>)>>,
    found: RefCell<Option<Found>>,
}

/// A search that isn't finished.
#[derive(Debug)]
struct Typing {
    input: Input,
    /// Where it began, and what was searched before.
    from: Pager,
    before: String,
}

impl<K: PartialEq> Page<K> {
    pub fn new(pager: Pager) -> Self {
        Self {
            pager,
            search: String::new(),
            typing: None,
            drawn: RefCell::default(),
            found: RefCell::default(),
        }
    }

    pub fn is_typing(&self) -> bool {
        self.typing.is_some()
    }

    pub fn is_searching(&self) -> bool {
        !self.search.is_empty()
    }

    /// Whether there is something to search.
    pub fn has_rows(&self) -> bool {
        self.text().is_some_and(|text| !text.doc.rows.is_empty())
    }

    /// What was drawn last, and the row with the cursor.
    pub fn at_cursor(&self) -> Option<(Rc<Text>, usize)> {
        let text = self.text()?;
        let index = self.pager.index(&text.doc);
        Some((text, index))
    }

    fn text(&self) -> Option<Rc<Text>> {
        let drawn = self.drawn.borrow();
        drawn.as_ref().map(|(_, text)| text.clone())
    }

    /// `make` is asked for the rows only if they changed.
    pub fn draw(
        &self,
        frame: &mut Frame,
        area: Rect,
        (hits, theme): (&Hits, Theme),
        (key, make): (K, impl FnOnce() -> Text),
    ) {
        let is_same = |(known, _): &(K, _)| *known == key;
        if !self.drawn.borrow().as_ref().is_some_and(is_same) {
            self.found.take();
            self.drawn.replace(Some((key, Rc::new(make()))));
        }
        let Some(text) = self.text() else {
            return;
        };
        let doc = &text.doc;
        if doc.rows.is_empty() {
            return;
        }
        let has_footer = doc.rows.len() > usize::from(area.height) || self.has_search();
        let rows = Rect {
            height: area.height.saturating_sub(u16::from(has_footer)),
            ..area
        };
        let rows = with_margin(rows);
        let matches = self.matches(doc);
        let (top, bottom) = self.pager.draw(frame, rows, doc, (true, &matches));
        for (index, row) in (top..bottom).zip(rows.rows()) {
            hits.add(row, Target::Choice(index.to_string()));
        }
        let Some(footer) = area.rows().next_back().filter(|_| has_footer) else {
            return;
        };
        let place = format!("{}-{bottom} of {}", top + 1, doc.rows.len());
        let room = usize::from(footer.width).saturating_sub(width(&place) + GAP.len());
        let place = Line::styled(place, theme.dim()).right_aligned();
        frame.render_widget(place, footer);
        let footer = Rect {
            width: u16::try_from(room).unwrap_or(footer.width),
            ..footer
        };
        self.draw_search(frame, footer, (hits, theme), &starts(&matches), doc);
    }

    fn has_search(&self) -> bool {
        self.is_typing() || self.is_searching()
    }

    fn draw_search(
        &self,
        frame: &mut Frame,
        area: Rect,
        (hits, theme): (&Hits, Theme),
        rows: &[usize],
        doc: &Doc,
    ) {
        if !self.has_search() {
            return;
        }
        let at = self.pager.index(doc);
        let found = match rows.iter().position(|row| *row == at) {
            _ if !self.is_searching() => String::new(),
            _ if rows.is_empty() => "no match".into(),
            Some(index) => format!("{} of {}", index + 1, rows.len()),
            None => format!("{} found", rows.len()),
        };
        let columns = usize::from(area.width);
        let room = columns.saturating_sub(width(&found) + GAP.len());
        let Some(typing) = &self.typing else {
            let name = fit(&clean(&self.search), room.saturating_sub("Search: ".len()));
            let text = format!("Search: {name}{GAP}{found}");
            frame.render_widget(Line::styled(text, theme.dim()), area);
            return;
        };
        // One column for the sign and one for the cursor.
        let limit = room.saturating_sub(2);
        let (before, after) = typing.input.visible(limit);
        let shown = format!("{before}{after}");
        let input = Target::Input {
            text: typing.input.text().into(),
            limit,
        };
        hits.add_row(area, [(1, None), (room, Some(input))]);
        let spans = [
            Span::styled("/", theme.key()),
            Span::raw(shown),
            Span::styled(format!("{GAP}{found}"), theme.dim()),
        ];
        frame.render_widget(Line::from_iter(spans), area);
        let x = area.x + u16::try_from(1 + width(before)).unwrap_or(0);
        frame.set_cursor_position(Position::new(x, area.y));
    }

    fn matches(&self, doc: &Doc) -> Rc<Vec<Match>> {
        if let Some((query, found)) = &*self.found.borrow()
            && *query == self.search
        {
            return found.clone();
        }
        let found = Rc::new(find(doc, &self.search));
        let kept = (self.search.clone(), found.clone());
        self.found.replace(Some(kept));
        found
    }

    /// `false` if the key means something else.
    pub fn on_key(&mut self, key: KeyEvent) -> bool {
        let Some(text) = self.text() else {
            return false;
        };
        if self.is_typing() {
            self.on_typed(key, &text.doc);
            return true;
        }
        if text.doc.rows.is_empty() {
            return false;
        }
        let is_ctrl = key.modifiers == KeyModifiers::CONTROL;
        let cmd = match key.code {
            KeyCode::Char('d') if is_ctrl => Cmd::HalfDown,
            KeyCode::Char('u') if is_ctrl => Cmd::HalfUp,
            _ if is_ctrl => return false,
            KeyCode::Char('j') | KeyCode::Down => Cmd::MoveDown,
            KeyCode::Char('k') | KeyCode::Up => Cmd::MoveUp,
            KeyCode::PageDown => Cmd::HalfDown,
            KeyCode::PageUp => Cmd::HalfUp,
            KeyCode::Char('g') | KeyCode::Home => Cmd::Top,
            KeyCode::Char('G') | KeyCode::End => Cmd::Bottom,
            KeyCode::Char('n') => return self.go_on(&text.doc, true),
            KeyCode::Char('N') => return self.go_on(&text.doc, false),
            KeyCode::Char('/') => {
                self.typing = Some(Typing {
                    input: Input::default(),
                    from: self.pager.clone(),
                    before: std::mem::take(&mut self.search),
                });
                return true;
            }
            KeyCode::Esc if self.is_searching() => {
                self.search.clear();
                return true;
            }
            _ => return false,
        };
        self.pager.on_cmd(cmd, &text.doc);
        true
    }

    fn on_typed(&mut self, key: KeyEvent, doc: &Doc) {
        match (key.code, &mut self.typing) {
            (KeyCode::Enter, _) => self.typing = None,
            (KeyCode::Esc, _) => {
                if let Some(typing) = self.typing.take() {
                    self.pager = typing.from;
                    self.search = typing.before;
                }
            }
            (_, Some(typing)) => {
                typing.input.on_key(key);
                self.follow(doc);
            }
            (_, None) => {}
        }
    }

    pub fn on_paste(&mut self, pasted: &str) {
        let text = self.text();
        if let Some((typing, text)) = self.typing.as_mut().zip(text) {
            typing.input.insert(pasted);
            self.follow(&text.doc);
        }
    }

    pub fn on_point(&mut self, text: &str, limit: usize, column: usize) {
        if let Some(typing) = &mut self.typing {
            typing.input.point(text, limit, column);
        }
    }

    /// Goes to the first match from where the search began.
    fn follow(&mut self, doc: &Doc) {
        let Some(typing) = &self.typing else {
            return;
        };
        self.search = typing.input.text().into();
        self.pager = typing.from.clone();
        let at = self.pager.index(doc);
        let rows = starts(&self.matches(doc));
        if let Some(row) = rows.iter().find(|row| **row >= at).or(rows.first()) {
            self.pager.jump(doc, *row);
        }
    }

    /// To the next match or the one before. After the last one comes the first.
    fn go_on(&mut self, doc: &Doc, is_forward: bool) -> bool {
        let rows = starts(&self.matches(doc));
        let at = self.pager.index(doc);
        let row = if is_forward {
            rows.iter().find(|row| **row > at).or(rows.first())
        } else {
            rows.iter().rfind(|row| **row < at).or(rows.last())
        };
        if let Some(row) = row {
            self.pager.jump(doc, *row);
        }
        true
    }

    /// Puts the cursor on a row that was clicked. `false` if it isn't there.
    pub fn on_choice(&mut self, id: &str) -> bool {
        let row = id.parse().ok().zip(self.text());
        let row = row.filter(|(index, text)| *index < text.doc.rows.len());
        if let Some((index, text)) = &row {
            self.typing = None;
            self.pager.go_to(&text.doc, *index);
        }
        row.is_some()
    }
}
