//! A long text that can only be read.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use crossterm::event::{KeyCode, KeyEvent};

use crate::ui::screens::post::Area;

#[derive(Debug)]
pub(super) struct Reader {
    text: String,
    /// The first visible row.
    top: Cell<usize>,
    height: Cell<usize>,
    /// The rows in so many columns. The text can be long, so they are made only once.
    rows: RefCell<(usize, Rc<[String]>)>,
}

impl Reader {
    pub fn new(text: String) -> Self {
        Self {
            text,
            top: Cell::new(0),
            height: Cell::new(1),
            rows: RefCell::new((0, Rc::new([]))),
        }
    }

    pub fn is_at_top(&self) -> bool {
        self.top.get() == 0
    }

    pub fn on_key(&mut self, event: KeyEvent) {
        let (top, page) = (self.top.get(), self.height.get().max(2) - 1);
        let last = self.last();
        let top = match event.code {
            KeyCode::Down | KeyCode::Enter => top + 1,
            KeyCode::Up => top.saturating_sub(1),
            KeyCode::PageDown | KeyCode::Char(' ') => top + page,
            KeyCode::PageUp => top.saturating_sub(page),
            KeyCode::Home => 0,
            KeyCode::End => last,
            _ => top,
        };
        self.top.set(top.min(last));
    }

    /// The last row that can be at the top.
    fn last(&self) -> usize {
        self.rows.borrow().1.len().saturating_sub(self.height.get())
    }

    /// The visible rows, and the numbers of the first one, of the last one and of all.
    pub fn view(&self, columns: usize, height: usize) -> (Vec<String>, [usize; 3]) {
        if self.rows.borrow().0 != columns {
            let area = Area::new(self.text.clone());
            area.view(columns, 1);
            let rows = area.rows();
            let rows = rows.iter().map(|row| area.shown(row)).collect();
            self.rows.replace((columns, rows));
        }
        self.height.set(height);
        let top = self.top.get().min(self.last());
        self.top.set(top);
        let rows = Rc::clone(&self.rows.borrow().1);
        let seen: Vec<_> = rows.iter().skip(top).take(height).cloned().collect();
        let place = [top + 1, top + seen.len(), rows.len()];
        (seen, place)
    }
}
