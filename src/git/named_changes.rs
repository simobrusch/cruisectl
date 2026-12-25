//! Changes of files that are found by their names. There can be very many of them.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use super::differ::Change;

#[derive(Default)]
pub(super) struct NamedChanges {
    all: Vec<Change>,
    now: HashMap<PathBuf, usize>,
    before: HashMap<PathBuf, usize>,
}

impl NamedChanges {
    pub fn add(&mut self, change: Change) {
        let at = self.all.len();
        self.now.insert(change.path.clone(), at);
        if let Some(old) = &change.old_path {
            self.before.insert(old.clone(), at);
        }
        self.all.push(change);
    }

    pub fn iter(&self) -> std::slice::Iter<'_, Change> {
        self.all.iter()
    }

    pub fn at(&self, path: &Path) -> Option<&Change> {
        self.now.get(path).map(|at| &self.all[*at])
    }

    /// The name that this file has got.
    pub fn new_name(&self, old: &Path) -> Option<&Path> {
        self.before.get(old).map(|at| self.all[*at].path.as_path())
    }

    /// The name that this file had.
    pub fn old_name<'a>(&'a self, path: &'a Path) -> &'a Path {
        let old = self.at(path).and_then(|change| change.old_path.as_deref());
        old.unwrap_or(path)
    }
}

impl From<Vec<Change>> for NamedChanges {
    fn from(changes: Vec<Change>) -> Self {
        let mut named = Self::default();
        for change in changes {
            named.add(change);
        }
        named
    }
}

impl<'a> IntoIterator for &'a NamedChanges {
    type Item = &'a Change;
    type IntoIter = std::slice::Iter<'a, Change>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}
