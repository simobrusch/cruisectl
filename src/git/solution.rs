//! Compares the solution of a merge with what main has changed, file by file.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::differ::Change;
use super::hunks::{Lines, Part, parts};
use super::lacking::{Content, Entries, Texts};
use super::listing::{Entry, Listing};
use super::missing::{Found, Missing, MissingChange, limited, shown, shown_besides};
use super::moved::MovedTo;
use super::named_changes::NamedChanges;
use super::place::Lacks;
use super::private::is_private;
use super::text_lines::{Counts, key};

/// A real merge takes much less than a second.
const PATIENCE: Duration = Duration::from_secs(15);
/// What was found has to be put into words after that.
const FOR_WORDS: Duration = Duration::from_secs(5);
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
    pub missing: NamedChanges,
    pub again: BTreeSet<PathBuf>,
    /// How long the marks in `merged` are, and those in `missing`.
    pub marks: usize,
    pub marks_again: usize,
    /// From `clean` to the solution.
    pub edits: NamedChanges,
    /// From ours to `clean`.
    pub by_main: NamedChanges,
    /// What main has done to the files in conflict.
    pub since_base: NamedChanges,
    /// How main calls files in conflict that we have given another name.
    pub names_in_main: HashMap<PathBuf, PathBuf>,
    pub texts: Texts,
    /// Files of ours to which Git has given another name in `merged`, since main has
    /// a folder in their place.
    pub put_aside: HashSet<PathBuf>,
    pub all_main: Listing,
}

/// What was found so far.
pub(super) struct Report<'a> {
    /// For the file that is looked at.
    pub until: Instant,
    end: Instant,
    places: BTreeMap<&'a Path, Vec<Found<'a>>>,
    /// What isn't a loss by itself, see `besides`.
    besides: BTreeMap<&'a Path, Vec<Found<'a>>>,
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
            besides: BTreeMap::new(),
            whole: BTreeMap::new(),
        }
    }

    pub fn next_file(&mut self) {
        self.until = self.end.min(Instant::now() + FOR_ONE_FILE);
    }

    /// For all files together.
    pub fn end(&self) -> Instant {
        self.end
    }

    pub fn whole(&mut self, path: &'a Path, what: Whole) {
        self.whole.entry(path).or_default().insert(what);
    }

    /// Notes what a place lacks. `None` if it would take too long to find out.
    pub fn place(&mut self, path: &'a Path, found: Option<Found<'a>>) {
        match found {
            None => self.whole(path, Whole::TooLong),
            Some(found) if found.lacks.is_empty() && found.lacks.joined.is_empty() => {}
            Some(found) => self.places.entry(path).or_default().push(found),
        }
    }

    /// Notes what is different from what Git has merged, without a line if only
    /// something else is.
    pub fn besides(&mut self, path: &'a Path, found: Vec<Found<'a>>) {
        self.besides.entry(path).or_default().extend(found);
    }

    fn has(&self, path: &Path) -> bool {
        self.besides.contains_key(path) || self.is_told(path)
    }

    /// Whether something is missing there.
    pub fn is_told(&self, path: &Path) -> bool {
        let mut places = self.places.get(path).into_iter().flatten();
        self.whole.contains_key(path) || places.any(|place| !place.lacks.is_empty())
    }

    /// Whether it was noted that the file as a whole is another one.
    pub fn is_whole_told(&self, path: &Path) -> bool {
        let whole = self.whole.get(path);
        whole.is_some_and(|whole| whole.iter().any(|what| *what != Whole::LineEnds))
    }

    /// Some lines of all places in a file, as far as they are known.
    pub fn lines(&self, path: &Path, of: for<'b> fn(&'b Lacks<'a>) -> &'b Lines<'a>) -> Counts<'a> {
        let places = self.places.get(path).into_iter().flatten();
        let lines = places.flat_map(|place| of(&place.lacks).clone());
        Counts::of_lines(&lines.collect::<Vec<_>>())
    }

    /// Lines of main in a file, each with the one with both changes that stands for
    /// it.
    pub fn joined(&self, path: &Path) -> Vec<(&'a [u8], &'a [u8])> {
        let places = self.places.get(path).into_iter().flatten();
        let lacks = places.map(|place| &place.lacks);
        let pairs = lacks.flat_map(|lacks| lacks.replaced.iter().zip(&lacks.joined));
        pairs.map(|(main, now)| (key(main), key(now))).collect()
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
        let end = Instant::now() + PATIENCE;
        self.lacks_until(end, end + FOR_WORDS)
    }

    /// Whatever wasn't compared at `end` or told at `last` took too long.
    fn lacks_until(&self, end: Instant, last: Instant) -> Vec<MissingChange> {
        let mut report = Report::new(end);
        for path in &self.conflicts {
            report.next_file();
            self.look_at_conflict(path, &mut report);
        }
        for change in &self.missing {
            report.next_file();
            self.look_at_change(change, &mut report);
        }
        for path in self.again.iter().map(PathBuf::as_path) {
            if self.missing.at(path).is_some() {
                continue;
            }
            match (self.now.get(path), self.clean.get(path)) {
                (Some(_), None) if self.ours.contains_key(path) => {
                    report.whole(path, Whole::Deletion);
                }
                (Some(now), Some(clean)) if now != clean => report.whole(path, Whole::Content),
                _ => {}
            }
        }
        self.look_at_returned(&mut report);
        for path in &self.conflicts {
            report.next_file();
            self.look_at_whole_conflict(path, &mut report);
        }
        for edit in &self.edits {
            report.next_file();
            self.look_besides(edit, &mut report);
        }
        self.told(&report, last)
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

    /// Main's version of a file in conflict, whatever its name is there.
    pub fn in_main(&self, path: &Path) -> Option<&Entry> {
        self.main.get(self.name_in_main(path))
    }

    fn name_in_main<'a>(&'a self, path: &'a Path) -> &'a Path {
        self.names_in_main.get(path).map_or(path, PathBuf::as_path)
    }

    /// What main has done to a file in conflict.
    pub fn by_main_since_base(&self, path: &Path) -> Option<&Change> {
        self.since_base.at(self.name_in_main(path))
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
        let new = self.edits.new_name(path);
        new.filter(|_| !self.now.contains_key(path)).unwrap_or(path)
    }

    /// The name that a file of the solution has in `clean`.
    pub fn before_edits<'a>(&'a self, path: &'a Path) -> &'a Path {
        self.edits.old_name(path)
    }

    /// The name that a file of `clean` has on our side.
    pub fn before_main<'a>(&'a self, path: &'a Path) -> &'a Path {
        self.by_main.old_name(path)
    }

    fn told(&self, report: &Report<'_>, until: Instant) -> Vec<MissingChange> {
        let mut changes = Vec::new();
        let places = report.places.keys().chain(report.besides.keys());
        let paths = places.chain(report.whole.keys()).copied();
        let paths: BTreeSet<&Path> = paths.filter(|path| report.has(path)).collect();
        let mut moved = MovedTo::of(self, &report.places, until);
        for path in paths {
            let mut add = |what, moved_to| {
                changes.push(MissingChange {
                    path: path.to_path_buf(),
                    id: self.now.get(path).map(|entry| entry.id.clone()),
                    main: self.of_main(path).cloned(),
                    what,
                    moved_to,
                });
            };
            if Instant::now() >= until {
                add(Missing::TooLong, Vec::new());
                continue;
            }
            let found = report.places.get(path).cloned().unwrap_or_default();
            let besides = report.besides.get(path).cloned().unwrap_or_default();
            let is_key = self.is_key(path) || shows_key(&found) || shows_key(&besides);
            let has_lines = found.iter().any(|place| !place.lacks.is_empty());
            let moved_to = moved.take(self, path, &found);
            let whole = report.whole.get(path).cloned().unwrap_or_default();
            if whole.contains(&Whole::Kind) {
                add(Missing::Kind, moved_to.clone());
            }
            if whole.contains(&Whole::Deletion) {
                add(Missing::Deletion, moved_to);
            } else if whole.contains(&Whole::Content) || (has_lines && is_key) {
                add(Missing::Content, moved_to);
            } else if whole.contains(&Whole::TooLong) {
                add(Missing::TooLong, moved_to);
            } else {
                if has_lines {
                    add(shown(found), moved_to.clone());
                }
                if whole.contains(&Whole::LineEnds) {
                    add(Missing::LineEnds, moved_to);
                }
            }
            if report.besides.contains_key(path) {
                let besides = if is_key { Vec::new() } else { besides };
                add(shown_besides(besides), Vec::new());
            }
        }
        limited(changes)
    }

    /// Main's file, whatever name it has in the solution. If main has it under yet
    /// another name, the merged one stands for it.
    fn of_main(&self, path: &Path) -> Option<&Entry> {
        let names = [path, self.before_edits(path)];
        let mut entries = names.iter().filter_map(|name| self.in_main(name));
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
            let main = self.in_main(name).filter(|entry| entry.is_file());
            let texts = texts.chain(main.and_then(|main| self.content(&main.id)));
            let mut texts = texts.chain(self.base_text(name));
            is_private(name, b"") || texts.any(|text| is_private(name, text))
        })
    }
}

fn shows_key(found: &[Found<'_>]) -> bool {
    let lacks = found.iter().map(|place| &place.lacks);
    let all = lacks.flat_map(|lacks| lacks.added.iter().chain(&lacks.removed));
    let all: Vec<&[u8]> = all.copied().collect();
    is_private(Path::new(""), &all.join(&b'\n'))
}

#[cfg(test)]
mod tests;
