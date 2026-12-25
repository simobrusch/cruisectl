//! What the mouse does in the text of a tab, and the links in it.

use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;

use super::subject::Subject;
use super::{Detail, Link, Tab, checks};
use crate::domain::{ItemRef, Snapshot};
use crate::ui::forms::Place;
use crate::ui::hits::RowId;
use crate::ui::text::width;

impl Detail {
    /// Puts the cursor on a row that was clicked. `false` if it says something
    /// else by now.
    pub fn select(&mut self, row: &RowId, s: &Snapshot) -> bool {
        let Some(subject) = Subject::find(&self.item, s) else {
            return false;
        };
        let doc = self.doc(&subject);
        let Some(index) = doc.find(row) else {
            return false;
        };
        self.before_search = None;
        self.pagers[self.tab.index()].go_to(&doc, index);
        true
    }

    /// Scrolls so many lines down, or up if negative.
    pub fn wheel(&mut self, lines: isize, s: &Snapshot) {
        if let Some(subject) = Subject::find(&self.item, s) {
            let doc = self.doc(&subject);
            self.pagers[self.tab.index()].wheel(&doc, lines);
        }
    }

    /// The row with the cursor.
    pub fn row(&self, s: &Snapshot) -> Option<RowId> {
        let doc = self.doc(&Subject::find(&self.item, s)?);
        doc.row_id(self.pagers[self.tab.index()].index(&doc))
    }

    /// What the user has in front of them, for a form about it.
    pub fn form_place(&self, s: &Snapshot) -> Place {
        let (item, tab, shown) = self.place();
        let opened = match item {
            ItemRef::Run(id) => Some(id),
            _ => None,
        };
        let row = self.row(s).filter(|_| tab == Tab::Checks);
        let at_cursor = row.and_then(|row| {
            let mut runs = s.runs.iter().map(|run| run.id);
            runs.find(|id| checks::part(*id) == row.part)
        });
        Place {
            item: Some(item),
            tab: Some(tab),
            pr: shown,
            run: at_cursor.or(opened),
            seen: self.seen_at_cursor(s).map(Box::new),
            said: self.said_at_cursor(s).map(Box::new),
        }
    }

    /// The row with the cursor and its links, each with its text.
    pub fn links(&self, s: &Snapshot) -> Option<(RowId, Vec<(String, Link)>)> {
        let subject = Subject::find(&self.item, s)?;
        let doc = self.doc(&subject);
        let index = self.pagers[self.tab.index()].index(&doc);
        let id = doc.row_id(index)?;
        let links = &doc.rows.get(index)?.links;
        let links = links.iter().map(|(columns, link)| {
            let text = between(&id.text, columns);
            (text, link.clone())
        });
        let links = links.collect();
        Some((id, links))
    }

    pub(super) fn has_link(&self, subject: &Subject) -> bool {
        let doc = self.doc(subject);
        let index = self.pagers[self.tab.index()].index(&doc);
        doc.rows.get(index).is_some_and(|row| !row.links.is_empty())
    }
}

/// What stands in these columns.
fn between(text: &str, columns: &Range<usize>) -> String {
    let mut at = 0;
    let inside = text.graphemes(true).filter(|letter| {
        let is_inside = columns.contains(&at);
        at += width(letter);
        is_inside
    });
    inside.collect::<String>().trim().into()
}
