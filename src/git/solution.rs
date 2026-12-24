//! Compares the solution of a merge with what main has changed, file by file.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::differ::Change;
use super::hunks::{Part, has_conflict, parts, with_side};
use super::lacking::{Entries, Texts};
use super::listing::Listing;
use super::missing::{Found, Missing, MissingChange, limited, shown};
use super::place::{Elsewhere, InFile};
use super::private::is_private;
use super::text_lines::Counts;

/// A real merge takes much less than a second.
const PATIENCE: Duration = Duration::from_secs(20);

/// All that is known about a merge, without a question to Git.
pub(super) struct Solution {
    pub ours: Entries,
    pub main: Entries,
    /// Both of them, with the parts of each conflict.
    pub merged: Entries,
    /// The same, but with our side of each conflict.
    pub clean: Entries,
    pub now: Entries,
    pub conflicts: BTreeSet<PathBuf>,
    /// What the solution lacks of `clean`, and files in which nobody can tell.
    pub missing: Vec<Change>,
    pub again: BTreeSet<PathBuf>,
    /// From `clean` to the solution.
    pub edits: Vec<Change>,
    /// From ours to `clean`.
    pub by_main: Vec<Change>,
    /// What main has done to the files in conflict.
    pub since_base: Vec<Change>,
    pub texts: Texts,
    pub all_ours: Listing,
}

/// What was found so far.
pub(super) struct Report<'a> {
    pub until: Instant,
    pub elsewhere: Elsewhere,
    places: BTreeMap<&'a Path, Vec<Found<'a>>>,
    whole: BTreeMap<&'a Path, BTreeSet<Whole>>,
}

/// What is said about a file without its lines. The first one says most.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Whole {
    Deletion,
    Content,
    LineEnds,
    Kind,
}

impl<'a> Report<'a> {
    pub fn whole(&mut self, path: &'a Path, what: Whole) {
        self.whole.entry(path).or_default().insert(what);
    }

    /// Notes what a place lacks. `None` if it would take too long to find out.
    pub fn place(&mut self, path: &'a Path, found: Option<Found<'a>>) {
        match found {
            None => self.whole(path, Whole::Content),
            Some(found) if found.lacks.is_empty() => {}
            Some(found) => self.places.entry(path).or_default().push(found),
        }
    }
}

impl Solution {
    /// Everything that has to be read.
    pub fn ids(&self) -> BTreeSet<String> {
        let entries = [&self.ours, &self.main, &self.merged, &self.clean, &self.now];
        let entries = entries.into_iter().flat_map(|entries| entries.values());
        let ids = entries.filter(|entry| entry.is_file());
        let changes = self.missing.iter().chain(&self.since_base);
        let more = changes.flat_map(|change| [&change.old_id, &change.id]);
        let more = more.filter(|id| id.bytes().any(|byte| byte != b'0'));
        ids.map(|entry| &entry.id).chain(more).cloned().collect()
    }

    pub fn lacks(&self) -> Vec<MissingChange> {
        let mut report = Report {
            until: Instant::now() + PATIENCE,
            elsewhere: self.elsewhere(),
            places: BTreeMap::new(),
            whole: BTreeMap::new(),
        };
        for path in &self.conflicts {
            self.look_at_conflict(path, &mut report);
        }
        for change in &self.missing {
            self.look_at_change(change, &mut report);
        }
        let known: HashSet<&Path> = self.missing.iter().map(|x| x.path.as_path()).collect();
        for path in self
            .again
            .iter()
            .filter(|path| !known.contains(path.as_path()))
        {
            match (self.now.get(path), self.clean.get(path)) {
                (Some(_), None) if self.ours.contains_key(path) => {
                    report.whole(path, Whole::Deletion);
                }
                (Some(now), Some(clean)) if now != clean => report.whole(path, Whole::Content),
                _ => {}
            }
        }
        self.told(&report)
    }

    /// Lines that the solution has moved to other files.
    fn elsewhere(&self) -> Elsewhere {
        let mut elsewhere = Elsewhere::default();
        for edit in &self.edits {
            let old = edit.old_path.as_ref().unwrap_or(&edit.path);
            let count = |entries, path| self.text(entries, path).map(Counts::of_text);
            let now = count(&self.now, &edit.path).unwrap_or_default();
            let clean = count(&self.clean, old).unwrap_or_default();
            let ours = count(&self.ours, old).unwrap_or_default();
            let others = [&clean, &ours, &self.main_side(old)];
            elsewhere.note(&edit.path, &now, &others);
        }
        elsewhere
    }

    /// `None` if it isn't there, or if it is no text.
    pub fn text(&self, entries: &Entries, path: &Path) -> Option<&[u8]> {
        let entry = entries.get(path).filter(|entry| entry.is_file())?;
        self.content(&entry.id)
    }

    pub fn content(&self, id: &str) -> Option<&[u8]> {
        self.texts.get(id)?.text()
    }

    pub fn parts(&self, path: &Path) -> Vec<Part<'_>> {
        self.text(&self.merged, path).map(parts).unwrap_or_default()
    }

    /// How often each line is there if main is right in each conflict.
    fn main_side(&self, path: &Path) -> Counts {
        let parts = self.parts(path);
        if has_conflict(&parts) {
            return Counts::of(&with_side(&parts, |hunk| &hunk.main));
        }
        let is_whole = self.conflicts.contains(path) && self.main.contains_key(path);
        let entries = if is_whole { &self.main } else { &self.clean };
        self.text(entries, path)
            .map(Counts::of_text)
            .unwrap_or_default()
    }

    /// `now` is the path of the file in the solution.
    pub fn in_file(&self, path: &Path, now: &Path) -> InFile {
        let count = |text: Option<&[u8]>| text.map(Counts::of_text).unwrap_or_default();
        InFile {
            path: now.to_path_buf(),
            ours: count(self.text(&self.ours, self.before_main(path))),
            main: self.main_side(path),
            now: count(self.text(&self.now, now)),
        }
    }

    /// The name that this file of `clean` has in the solution.
    pub fn after<'a>(&'a self, path: &'a Path) -> &'a Path {
        let renamed = |edit: &&Change| edit.old_path.as_deref() == Some(path);
        match self.edits.iter().find(renamed) {
            Some(edit) if !self.now.contains_key(path) => &edit.path,
            _ => path,
        }
    }

    /// The name that a file of the solution has in `clean`.
    pub fn before_edits<'a>(&'a self, path: &'a Path) -> &'a Path {
        let edit = self.edits.iter().find(|edit| edit.path == path);
        let old = edit.and_then(|edit| edit.old_path.as_deref());
        old.unwrap_or(path)
    }

    /// The name that a file of `clean` has on our side.
    pub fn before_main<'a>(&'a self, path: &'a Path) -> &'a Path {
        let change = self.by_main.iter().find(|change| change.path == path);
        let old = change.and_then(|change| change.old_path.as_deref());
        old.unwrap_or(path)
    }

    fn told(&self, report: &Report<'_>) -> Vec<MissingChange> {
        let mut changes = Vec::new();
        let paths: BTreeSet<&Path> = report
            .places
            .keys()
            .chain(report.whole.keys())
            .copied()
            .collect();
        for path in paths {
            let id = self.now.get(path).map(|entry| entry.id.clone());
            let mut add = |what| {
                changes.push(MissingChange {
                    path: path.to_path_buf(),
                    id: id.clone(),
                    what,
                });
            };
            let whole = report.whole.get(path).cloned().unwrap_or_default();
            if whole.contains(&Whole::Kind) {
                add(Missing::Kind);
            }
            if whole.contains(&Whole::Deletion) {
                add(Missing::Deletion);
            } else if whole.contains(&Whole::Content) || self.is_key(path) {
                add(Missing::Content);
            } else if whole.contains(&Whole::LineEnds) {
                add(Missing::LineEnds);
            } else if let Some(places) = report.places.get(path) {
                add(shown(places.clone()));
            }
        }
        limited(changes)
    }

    /// Nobody should see the lines of a key.
    fn is_key(&self, path: &Path) -> bool {
        let all = [&self.now, &self.clean, &self.main, &self.ours];
        let mut texts = all.iter().filter_map(|entries| self.text(entries, path));
        is_private(path, b"") || texts.any(|text| is_private(path, text))
    }
}
