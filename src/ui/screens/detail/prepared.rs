//! Keeps the rows of a tab, because a long output takes a while to prepare.

use std::cell::RefCell;
use std::rc::Rc;

use super::doc::Doc;
use super::search::{Match, find};
use super::{PrId, Tab};
use crate::ui::theme::Theme;

/// What the rows depend on, as long as the data is the same.
#[derive(PartialEq)]
pub struct Basis {
    pub tab: Tab,
    pub pr: Option<PrId>,
    pub width: usize,
    pub theme: Theme,
    /// The times in the text.
    pub times: Vec<String>,
}

type Found = (String, Rc<Vec<Match>>);

/// The rows and matches that were needed last.
#[derive(Default)]
pub struct Prepared {
    doc: RefCell<Option<(Basis, Rc<Doc>)>>,
    found: RefCell<Option<Found>>,
}

impl Prepared {
    pub fn doc(&self, basis: Basis, make: impl FnOnce() -> Doc) -> Rc<Doc> {
        if let Some((kept, doc)) = &*self.doc.borrow()
            && *kept == basis
        {
            return doc.clone();
        }
        let doc = Rc::new(make());
        self.found.take();
        self.doc.replace(Some((basis, doc.clone())));
        doc
    }

    /// The matches in the rows that [`doc`](Self::doc) returned last.
    pub fn matches(&self, doc: &Doc, query: &str) -> Rc<Vec<Match>> {
        if let Some((kept, found)) = &*self.found.borrow()
            && kept == query
        {
            return found.clone();
        }
        let found = Rc::new(find(doc, query));
        self.found.replace(Some((query.into(), found.clone())));
        found
    }
}

#[cfg(test)]
mod tests {
    use ratatui::text::Span;

    use super::*;

    fn basis(width: usize, time: &str) -> Basis {
        Basis {
            tab: Tab::Agent,
            pr: None,
            width,
            theme: Theme::default(),
            times: vec![time.into()],
        }
    }

    #[test]
    fn the_same_rows_and_matches_are_made_once() {
        let prepared = Prepared::default();
        let doc = |basis: Basis, text: &str| {
            let width = basis.width;
            prepared.doc(basis, || {
                let mut doc = Doc::new(width, Theme::default());
                doc.line(vec![Span::raw(text.to_string())]);
                doc
            })
        };

        let first = doc(basis(40, "1m"), "one");
        let matches = prepared.matches(&first, "o");
        assert!(Rc::ptr_eq(&first, &doc(basis(40, "1m"), "two")));
        assert!(Rc::ptr_eq(&matches, &prepared.matches(&first, "o")));
        assert_eq!(prepared.matches(&first, "x").len(), 0);
        for other in [basis(41, "1m"), basis(41, "2m")] {
            let made = doc(other, "none of it");
            assert!(!Rc::ptr_eq(&first, &made));
            assert_eq!(prepared.matches(&made, "o").len(), 2);
        }
    }
}
