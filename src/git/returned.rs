//! Finds lines and files that main has deleted, but that the solution of a merge
//! has at another place.
//!
//! In its own file, each deleted line counts, however it looks now (see `traces`).
//! In another one, only a line that tells enough does, and a file if most of its
//! lines are there.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::Instant;

use super::differ::Change;
use super::hunks::{Hunk, Lines, Part, has_conflict, lines, with_side};
use super::lacking::Entries;
use super::missing::Found;
use super::place::Lacks;
use super::solution::{Report, Solution, Whole};
use super::text_lines::{Counts, is_quiet, key, token_places};
use super::traces::{Allowed, traces};

/// Lines with fewer words and signs, such as `return None;`, are in many places,
/// and nothing tells that one comes from another.
const TELLING: usize = 4;
/// So many words or signs can be before a line that somebody has only put away.
const BEFORE: usize = 4;
const LONGEST: usize = 200;

/// A line that so many deleted files have doesn't tell which one is back.
const FILES: usize = 16;

/// The lines of a file on each side of its conflicts.
#[derive(Default)]
struct Sides<'a> {
    base: Counts<'a>,
    main: Counts<'a>,
    ours: Counts<'a>,
}

impl<'a> Sides<'a> {
    fn add(&mut self, hunk: &Hunk<'a>) {
        let keys = |lines: &Lines<'a>| lines.iter().map(|line| key(line)).collect::<Vec<_>>();
        self.base.add(keys(&hunk.base));
        self.main.add(keys(&hunk.main));
        self.ours.add(keys(&hunk.ours));
    }

    /// How often a line may be there, if it is `clean` times there with our side.
    fn allowed(&self, line: &[u8], clean: usize) -> usize {
        let ours = self.ours.get(line);
        let by_us = ours.saturating_sub(self.base.get(line));
        clean.saturating_sub(ours) + self.main.get(line) + by_us
    }
}

/// What main has deleted.
#[derive(Default)]
struct Gone<'a> {
    /// By their files.
    lines: HashMap<&'a Path, HashSet<&'a [u8]>>,
    /// Without the space at the start, and with whether it comes from a file with
    /// a key. Main has them nowhere else.
    anywhere: HashMap<&'a [u8], bool>,
    ids: HashSet<&'a str>,
    /// How many different lines each deleted file has, and in which of them a line
    /// is.
    files: Vec<usize>,
    in_files: HashMap<&'a [u8], Vec<usize>>,
}

impl Solution {
    pub fn look_at_returned<'a>(&'a self, report: &mut Report<'a>) {
        report.next_file();
        let gone = self.gone(report.end());
        for edit in &self.edits {
            report.next_file();
            let path = edit.path.as_path();
            if !edit.is_there() || self.now.get(path) == self.main.get(path) {
                continue;
            }
            let Some(gone) = &gone else {
                report.whole(path, Whole::TooLong);
                continue;
            };
            let is_new = edit.id != edit.old_id;
            if is_new && gone.ids.contains(edit.id.as_str()) {
                report.whole(path, Whole::Deletion);
            }
            if self.is_too_big(self.now.get(path)) {
                report.whole(path, Whole::Content);
            }
            if !edit.was_there() && self.is_file_back(path, gone) {
                report.whole(path, Whole::Deletion);
            }
            let is_done = self.look_at_own_lines(edit, gone, report);
            let is_done = is_done.and_then(|()| self.look_at_new_lines(edit, gone, report));
            if is_done.is_none() {
                report.whole(path, Whole::TooLong);
            }
        }
    }

    /// `None` if it would take too long.
    fn gone(&self, until: Instant) -> Option<Gone<'_>> {
        let mut gone = Gone::default();
        let mut new = HashSet::new();
        for change in &self.by_main {
            if Instant::now() >= until {
                return None;
            }
            let before = change.old_path.as_deref().unwrap_or(&change.path);
            let ours = self.counts(&self.ours, before);
            let clean = self.counts(&self.clean, &change.path);
            gone.note(&change.path, [&ours, &clean], self.is_key(before));
            new.extend(has_more(&clean, &ours).map(<[u8]>::trim_ascii_start));
        }
        for path in &self.conflicts {
            if Instant::now() >= until {
                return None;
            }
            let sides = self.sides(path);
            gone.note(path, [&sides.base, &sides.main], self.is_key(path));
            new.extend(has_more(&sides.main, &sides.base).map(<[u8]>::trim_ascii_start));
        }
        for line in new {
            if Instant::now() >= until {
                return None;
            }
            gone.anywhere.remove(line);
            for part in parts_of(line) {
                gone.anywhere.remove(part);
            }
        }
        let changes = self.by_main.iter().chain(&self.since_base);
        for change in changes.filter(|change| !change.is_there()) {
            let id = change.old_id.as_str();
            let text = self.content(id);
            if text != Some(b"") && gone.ids.insert(id) {
                gone.note_file(text.unwrap_or_default());
            }
        }
        for id in self.all_main.ids() {
            gone.ids.remove(id);
        }
        Some(gone)
    }

    /// Whether this new file has most lines of a file that main has deleted.
    fn is_file_back(&self, path: &Path, gone: &Gone<'_>) -> bool {
        let now = self.counts(&self.now, path);
        let mut many: HashMap<usize, usize> = HashMap::new();
        let files = now.iter().filter_map(|(line, _)| gone.in_files.get(line));
        for file in files.flatten() {
            *many.entry(*file).or_default() += 1;
        }
        many.iter().any(|(file, many)| many * 2 > gone.files[*file])
    }

    /// Lines that main has deleted in this file.
    fn look_at_own_lines<'a>(
        &'a self,
        edit: &'a Change,
        gone: &Gone<'a>,
        report: &mut Report<'a>,
    ) -> Option<()> {
        let path = edit.path.as_path();
        let old = edit.old_path.as_deref().unwrap_or(path);
        let Some(here) = gone.lines.get(old) else {
            return Some(());
        };
        let now = lines(self.text(&self.now, path).unwrap_or_default());
        let known = report.lines(path, |lacks| &lacks.removed);
        let mut found = Vec::new();
        for at in traces(here, &self.allowed(old), &now, report.until)? {
            if known.get(key(now[at])) == 0 {
                add(&mut found, at + 1, now[at]);
            }
        }
        for found in found {
            report.place(path, Some(found));
        }
        Some(())
    }

    /// `path` is as `clean` has it.
    fn allowed(&self, path: &Path) -> Allowed<'_> {
        let parts = self.parts(path);
        let is_in_conflict = self.conflicts.contains(path);
        if is_in_conflict && has_conflict(&parts) {
            let hunks = || {
                parts.iter().filter_map(|part| match part {
                    Part::Conflict(hunk) => Some(hunk),
                    Part::Clean(_) => None,
                })
            };
            return Allowed {
                main: with_side(&parts, |hunk| &hunk.main),
                base: hunks().flat_map(|hunk| hunk.base.clone()).collect(),
                ours: hunks().flat_map(|hunk| hunk.ours.clone()).collect(),
            };
        }
        if is_in_conflict && !self.is_merged(path) {
            let main = self.in_main(path).and_then(|main| self.content(&main.id));
            return Allowed {
                main: lines(main.unwrap_or_default()),
                base: lines(self.base_text(path).unwrap_or_default()),
                ours: lines(self.text(&self.ours, path).unwrap_or_default()),
            };
        }
        Allowed {
            main: lines(self.text(&self.clean, path).unwrap_or_default()),
            base: Vec::new(),
            ours: Vec::new(),
        }
    }

    fn counts(&self, entries: &Entries, path: &Path) -> Counts<'_> {
        let text = self.text(entries, path).unwrap_or_default();
        Counts::of_lines(&lines(text))
    }

    fn sides(&self, path: &Path) -> Sides<'_> {
        let mut sides = Sides::default();
        let parts = self.parts(path);
        if has_conflict(&parts) {
            for part in &parts {
                if let Part::Conflict(hunk) = part {
                    sides.add(hunk);
                }
            }
        } else if !self.is_merged(path) {
            let main = self.in_main(path).and_then(|main| self.content(&main.id));
            sides.add(&Hunk {
                base: lines(self.base_text(path).unwrap_or_default()),
                main: lines(main.unwrap_or_default()),
                ours: lines(self.text(&self.ours, path).unwrap_or_default()),
            });
        }
        sides
    }

    /// Lines that main has deleted anywhere. `None` if it would take too long.
    fn look_at_new_lines<'a>(
        &'a self,
        edit: &'a Change,
        gone: &Gone<'a>,
        report: &mut Report<'a>,
    ) -> Option<()> {
        let path = edit.path.as_path();
        let old = edit.old_path.as_deref().unwrap_or(path);
        let ours = self.counts(&self.ours, self.before_main(old));
        let clean = self.counts(&self.clean, old);
        let sides = self.sides(old);
        let known = report.lines(path, |lacks| &lacks.removed);
        let mut seen: HashMap<&[u8], usize> = HashMap::new();
        let mut found: Vec<Found<'a>> = Vec::new();
        let now = self.text(&self.now, path).unwrap_or_default();
        for (at, whole) in lines(now).into_iter().enumerate() {
            if Instant::now() >= report.until {
                return None;
            }
            let line = key(whole);
            let seen = seen.entry(line).or_default();
            *seen += 1;
            if *seen <= sides.allowed(line, clean.get(line)) || is_quiet(line) {
                continue;
            }
            let is_known = clean.get(line) + ours.get(line) + sides.main.get(line) > 0;
            let mut parts = parts_of(line).filter(|_| !is_known);
            let anywhere = gone.anywhere.get(line.trim_ascii_start());
            let anywhere = anywhere.or_else(|| parts.find_map(|part| gone.anywhere.get(part)));
            if anywhere == Some(&true) {
                report.whole(path, Whole::Content);
            }
            if anywhere.is_none() || known.get(line) > 0 {
                continue;
            }
            add(&mut found, at + 1, whole);
        }
        for found in found {
            report.place(path, Some(found));
        }
        Some(())
    }
}

/// Lines that follow each other are one place.
pub(super) fn add<'a>(found: &mut Vec<Found<'a>>, line: usize, text: &'a [u8]) {
    match found.last_mut() {
        Some(last) if last.line + last.lacks.removed.len() == line => {
            last.lacks.removed.push(text);
        }
        _ => found.push(Found {
            line,
            was_in_conflict: false,
            lacks: Lacks {
                added: Vec::new(),
                removed: vec![text],
                joined: Vec::new(),
            },
        }),
    }
}

impl<'a> Gone<'a> {
    /// `path` is as `clean` has it.
    fn note(&mut self, path: &'a Path, [old, left]: [&Counts<'a>; 2], is_key: bool) {
        for line in has_more(old, left).filter(|line| !is_quiet(line)) {
            self.lines.entry(path).or_default().insert(line);
            if token_places(line).len() >= TELLING {
                *self.anywhere.entry(line.trim_ascii_start()).or_default() |= is_key;
            }
        }
    }
}

impl<'a> Gone<'a> {
    /// A file with one line only is like any other line.
    fn note_file(&mut self, text: &'a [u8]) {
        let lines = Counts::of_lines(&lines(text));
        let lines = lines.iter().map(|(line, _)| line);
        let lines: Vec<&[u8]> = lines.filter(|line| !is_quiet(line)).collect();
        if lines.len() < 2 {
            return;
        }
        for line in &lines {
            let files = self.in_files.entry(line).or_default();
            if files.len() < FILES {
                files.push(self.files.len());
            }
        }
        self.files.push(lines.len());
    }
}

/// The lines that `one` has more often than `other`.
fn has_more<'a>(one: &Counts<'a>, other: &Counts<'a>) -> impl Iterator<Item = &'a [u8]> {
    let more = one.iter().filter(|(line, count)| *count > other.get(line));
    more.map(|(line, _)| line)
}

/// All that can be an old line in this one, with something before or after it.
fn parts_of(line: &[u8]) -> impl Iterator<Item = &[u8]> {
    let places = token_places(line);
    let count = if places.len() > LONGEST {
        0
    } else {
        places.len()
    };
    let starts = 0..=BEFORE.min(count);
    let parts =
        starts.flat_map(move |start| (start + TELLING..=count).map(move |end| (start, end)));
    parts.map(move |(start, end)| &line[places[start].start..places[end - 1].end])
}
