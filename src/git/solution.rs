//! Compares the solution of a merge with what main has changed, file by file.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::differ::Change;
use super::hunks::{Part, parts};
use super::lacking::{Content, Entries, Texts};
use super::listing::{Entry, Listing};
use super::missing::{Found, Missing, MissingChange, digest, limited, shown};
use super::moved::MovedTo;
use super::private::is_private;
use super::text_lines::key;

/// A real merge takes much less than a second.
const PATIENCE: Duration = Duration::from_secs(20);
/// So one slow file doesn't use up the time of the others.
const FOR_ONE_FILE: Duration = Duration::from_secs(2);

/// All that is known about a merge, without a question to Git.
#[derive(Default)]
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
    /// How long the marks in `merged` are, and those in `missing`.
    pub marks: usize,
    pub marks_again: usize,
    /// From `clean` to the solution.
    pub edits: Vec<Change>,
    /// From ours to `clean`.
    pub by_main: Vec<Change>,
    /// What main has done to the files in conflict.
    pub since_base: Vec<Change>,
    pub texts: Texts,
    pub all_ours: Listing,
    pub all_main: Listing,
}

/// What was found so far.
pub(super) struct Report<'a> {
    /// For the file that is looked at.
    pub until: Instant,
    end: Instant,
    places: BTreeMap<&'a Path, Vec<Found<'a>>>,
    whole: BTreeMap<&'a Path, BTreeSet<Whole>>,
}

/// What is said about a file without its lines. The first one says most.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Whole {
    Deletion,
    Content,
    TooLong,
    LineEnds,
    Kind,
}

impl<'a> Report<'a> {
    fn new(end: Instant) -> Self {
        Self {
            until: end,
            end,
            places: BTreeMap::new(),
            whole: BTreeMap::new(),
        }
    }

    pub fn next_file(&mut self) {
        self.until = self.end.min(Instant::now() + FOR_ONE_FILE);
    }

    pub fn whole(&mut self, path: &'a Path, what: Whole) {
        self.whole.entry(path).or_default().insert(what);
    }

    /// Notes what a place lacks. `None` if it would take too long to find out.
    pub fn place(&mut self, path: &'a Path, found: Option<Found<'a>>) {
        match found {
            None => self.whole(path, Whole::TooLong),
            Some(found) if found.lacks.is_empty() => {}
            Some(found) => self.places.entry(path).or_default().push(found),
        }
    }

    /// The lines of a file that should be gone, as far as they are known.
    pub fn removed(&self, path: &Path) -> HashSet<&'a [u8]> {
        let places = self.places.get(path).into_iter().flatten();
        let lines = places.flat_map(|place| &place.lacks.removed);
        lines.map(|line| key(line)).collect()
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
        self.lacks_until(Instant::now() + PATIENCE)
    }

    fn lacks_until(&self, end: Instant) -> Vec<MissingChange> {
        let mut report = Report::new(end);
        for path in &self.conflicts {
            report.next_file();
            self.look_at_conflict(path, &mut report);
        }
        for change in &self.missing {
            report.next_file();
            self.look_at_change(change, &mut report);
        }
        let known: HashSet<&Path> = self.missing.iter().map(|x| x.path.as_path()).collect();
        let again = self.again.iter().map(PathBuf::as_path);
        for path in again.filter(|path| !known.contains(path)) {
            match (self.now.get(path), self.clean.get(path)) {
                (Some(_), None) if self.ours.contains_key(path) => {
                    report.whole(path, Whole::Deletion);
                }
                (Some(now), Some(clean)) if now != clean => report.whole(path, Whole::Content),
                _ => {}
            }
        }
        self.look_at_returned(&mut report);
        self.told(&report)
    }

    /// `None` if it isn't there, or if it is no text.
    pub fn text(&self, entries: &Entries, path: &Path) -> Option<&[u8]> {
        let entry = entries.get(path).filter(|entry| entry.is_file())?;
        self.content(&entry.id)
    }

    pub fn content(&self, id: &str) -> Option<&[u8]> {
        self.texts.get(id)?.text()
    }

    pub fn is_too_big(&self, entry: Option<&Entry>) -> bool {
        let content = entry.and_then(|entry| self.texts.get(&entry.id));
        matches!(content, Some(Content::TooBig))
    }

    pub fn parts(&self, path: &Path) -> Vec<Part<'_>> {
        let text = self.text(&self.merged, path);
        text.map(|text| parts(text, self.marks)).unwrap_or_default()
    }

    /// What main has done to a file in conflict.
    pub fn by_main_since_base(&self, path: &Path) -> Option<&Change> {
        self.since_base.iter().find(|change| change.path == path)
    }

    /// As the file in conflict was before both sides changed it.
    pub fn base_text(&self, path: &Path) -> Option<&[u8]> {
        let change = self.by_main_since_base(path);
        match change.filter(|change| change.was_there()) {
            Some(change) => self.content(&change.old_id),
            None => Some(b""),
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
        old_name(&self.edits, path)
    }

    /// The name that a file of `clean` has on our side.
    pub fn before_main<'a>(&'a self, path: &'a Path) -> &'a Path {
        old_name(&self.by_main, path)
    }

    fn told(&self, report: &Report<'_>) -> Vec<MissingChange> {
        let mut changes = Vec::new();
        let paths = report.places.keys().chain(report.whole.keys());
        let paths: BTreeSet<&Path> = paths.copied().collect();
        let mut moved = MovedTo::of(self, &report.places);
        for path in paths {
            let found = report
                .places
                .get(path)
                .map(Vec::as_slice)
                .unwrap_or_default();
            let moved_to = moved.take(self, path, found);
            let mut add = |what| {
                changes.push(MissingChange {
                    path: path.to_path_buf(),
                    id: self.now.get(path).map(|entry| entry.id.clone()),
                    main: self.of_main(path).cloned(),
                    what,
                    moved_to: moved_to.clone(),
                });
            };
            let whole = report.whole.get(path).cloned().unwrap_or_default();
            if whole.contains(&Whole::Kind) {
                add(Missing::Kind);
            }
            let is_key = || self.is_key(path) || shows_key(found);
            if whole.contains(&Whole::Deletion) {
                add(Missing::Deletion);
            } else if whole.contains(&Whole::Content) || (!found.is_empty() && is_key()) {
                add(Missing::Content);
            } else if whole.contains(&Whole::TooLong) {
                add(Missing::TooLong);
            } else if whole.contains(&Whole::LineEnds) && found.is_empty() {
                add(Missing::LineEnds);
            } else if !found.is_empty() {
                add(shown(found.to_vec(), digest(found)));
            }
        }
        limited(changes)
    }

    /// Main's file, whatever name it has in the solution. If main has it under yet
    /// another name, the merged one stands for it.
    fn of_main(&self, path: &Path) -> Option<&Entry> {
        let names = [path, self.before_edits(path)];
        let mut entries = names.iter().filter_map(|name| self.main.get(*name));
        let main = entries.next();
        main.or_else(|| names.iter().find_map(|name| self.merged.get(*name)))
    }

    /// Nobody should see the lines of a key, under whatever name it is there.
    pub fn is_key(&self, path: &Path) -> bool {
        let clean = self.before_edits(path);
        let names = [path, clean, self.before_main(clean), self.before_main(path)];
        let all = [&self.now, &self.clean, &self.main, &self.ours, &self.merged];
        names.into_iter().any(|name| {
            let texts = all.iter().filter_map(|entries| self.text(entries, name));
            let mut texts = texts.chain(self.base_text(name));
            is_private(name, b"") || texts.any(|text| is_private(name, text))
        })
    }
}

fn old_name<'a>(changes: &'a [Change], path: &'a Path) -> &'a Path {
    let change = changes.iter().find(|change| change.path == path);
    let old = change.and_then(|change| change.old_path.as_deref());
    old.unwrap_or(path)
}

fn shows_key(found: &[Found<'_>]) -> bool {
    let lacks = found.iter().map(|place| &place.lacks);
    let all = lacks.flat_map(|lacks| lacks.added.iter().chain(&lacks.removed));
    let all: Vec<&[u8]> = all.copied().collect();
    is_private(Path::new(""), &all.join(&b'\n'))
}

#[cfg(test)]
mod tests;
