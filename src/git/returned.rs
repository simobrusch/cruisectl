//! Finds lines and files that main has deleted, but that the solution of a merge
//! has at another place.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::Instant;

use super::differ::Change;
use super::hunks::{Hunk, Lines, Part, has_conflict, lines};
use super::lacking::Entries;
use super::missing::Found;
use super::place::Lacks;
use super::solution::{Report, Solution, Whole};
use super::text_lines::{Counts, is_quiet, key, token_places};

/// Lines with fewer words and signs, such as `return None;`, are in many places,
/// and nothing tells that one comes from another.
const TELLING: usize = 4;
/// So many words or signs can be before a line that somebody has only put away.
const BEFORE: usize = 4;
const LONGEST: usize = 200;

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
}

impl Solution {
    pub fn look_at_returned<'a>(&'a self, report: &mut Report<'a>) {
        let gone = self.gone();
        for edit in &self.edits {
            report.next_file();
            let path = edit.path.as_path();
            if !edit.is_there() || self.now.get(path) == self.main.get(path) {
                continue;
            }
            let is_new = edit.id != edit.old_id;
            if is_new && gone.ids.contains(edit.id.as_str()) && !self.all_main.has(&edit.id) {
                report.whole(path, Whole::Deletion);
            }
            if self.is_too_big(self.now.get(path)) {
                report.whole(path, Whole::Content);
            }
            if self.look_at_new_lines(edit, &gone, report).is_none() {
                report.whole(path, Whole::TooLong);
            }
        }
    }

    fn gone(&self) -> Gone<'_> {
        let mut gone = Gone::default();
        let mut new = HashSet::new();
        for change in &self.by_main {
            let before = change.old_path.as_deref().unwrap_or(&change.path);
            let ours = self.counts(&self.ours, before);
            let clean = self.counts(&self.clean, &change.path);
            gone.note(&change.path, [&ours, &clean], self.is_key(before));
            new.extend(has_more(&clean, &ours).map(<[u8]>::trim_ascii_start));
        }
        for path in &self.conflicts {
            let sides = self.sides(path);
            gone.note(path, [&sides.base, &sides.main], self.is_key(path));
            new.extend(has_more(&sides.main, &sides.base).map(<[u8]>::trim_ascii_start));
        }
        for line in new {
            gone.anywhere.remove(line);
            for part in parts_of(line) {
                gone.anywhere.remove(part);
            }
        }
        let changes = self.by_main.iter().chain(&self.since_base);
        let deleted = changes.filter(|change| !change.is_there());
        let deleted = deleted.map(|change| change.old_id.as_str());
        let is_empty = |id: &&str| self.content(id).is_some_and(<[u8]>::is_empty);
        gone.ids = deleted.filter(|id| !is_empty(id)).collect();
        gone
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
            sides.add(&Hunk {
                base: lines(self.base_text(path).unwrap_or_default()),
                main: lines(self.text(&self.main, path).unwrap_or_default()),
                ours: lines(self.text(&self.ours, path).unwrap_or_default()),
            });
        }
        sides
    }

    /// `None` if it would take too long.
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
        let here = gone.lines.get(old);
        let known = report.removed(path);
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
            let is_back = anywhere.is_some() || here.is_some_and(|here| here.contains(line));
            if !is_back || known.contains(line) {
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
fn add<'a>(found: &mut Vec<Found<'a>>, line: usize, text: &'a [u8]) {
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
