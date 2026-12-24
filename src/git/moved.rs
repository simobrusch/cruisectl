//! Tells where lines of main are now, if the solution of a merge has them at
//! another place. That is a question too: a note or a dead part of the program can
//! have them.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::time::Instant;

use super::hunks::lines;
use super::missing::Found;
use super::solution::Solution;
use super::text_lines::{Counts, is_quiet, key};

/// More of them only make it harder to see the first ones.
const MOST: usize = 5;

/// A line in a file as it is now, from 1.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Spot {
    pub path: PathBuf,
    pub line: usize,
}

/// Each of them is told only once, or one copy would stand for two.
#[derive(Default)]
pub(super) struct MovedTo<'a> {
    lines: HashMap<&'a [u8], Vec<Spot>>,
    /// Whole files, by their IDs.
    files: HashMap<&'a str, Vec<Spot>>,
}

impl<'a> MovedTo<'a> {
    /// Whatever isn't looked at in time isn't found.
    pub fn of(
        solution: &'a Solution,
        places: &BTreeMap<&'a Path, Vec<Found<'a>>>,
        until: Instant,
    ) -> Self {
        let mut moved = Self::default();
        for place in places.values().flatten() {
            for line in place.lacks.added.iter().filter(|line| !is_quiet(line)) {
                moved.lines.entry(key(line)).or_default();
            }
        }
        // From the last one to the first, since they are taken from the end.
        for edit in solution.edits.iter().rev().filter(|edit| edit.is_there()) {
            if Instant::now() >= until {
                break;
            }
            if edit.id != edit.old_id || edit.old_path.is_some() {
                let first = Spot {
                    path: edit.path.clone(),
                    line: 1,
                };
                moved.files.entry(&edit.id).or_default().push(first);
            }
            if !moved.lines.is_empty() {
                moved.note(solution, &edit.path);
            }
        }
        moved
    }

    fn note(&mut self, solution: &'a Solution, path: &'a Path) {
        let text = |entries, path| solution.text(entries, path).unwrap_or_default();
        let before = lines(text(&solution.clean, solution.before_edits(path)));
        let before = Counts::of_lines(&before);
        let now = lines(text(&solution.now, path));
        let mut left = Counts::of_lines(&now);
        for (at, line) in now.iter().enumerate().rev() {
            let line = key(line);
            // The first ones are those that were there before.
            let is_new = left.take(line) > before.get(line);
            if let (true, Some(spots)) = (is_new, self.lines.get_mut(line)) {
                spots.push(Spot {
                    path: path.to_path_buf(),
                    line: at + 1,
                });
            }
        }
    }

    /// Where the lines of this file are, one spot for lines that follow each other.
    pub fn take(&mut self, solution: &Solution, path: &Path, found: &[Found<'_>]) -> Vec<Spot> {
        let gone = solution.missing.at(path);
        let whole = gone
            .filter(|change| !change.was_there())
            .and_then(|change| self.files.get_mut(change.id.as_str()));
        if let Some(spot) = whole.and_then(Vec::pop) {
            return vec![spot];
        }
        let lines = found.iter().flat_map(|place| &place.lacks.added);
        let spots = lines.filter_map(|line| self.lines.get_mut(key(line))?.pop());
        let mut spots: Vec<Spot> = spots.collect();
        spots.sort();
        let mut before: Option<Spot> = None;
        spots.retain(|spot| {
            let follows = before
                .as_ref()
                .is_some_and(|before| before.path == spot.path && before.line + 1 == spot.line);
            before = Some(spot.clone());
            !follows
        });
        spots.truncate(MOST);
        spots
    }
}
