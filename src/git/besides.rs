//! Looks at a file as a whole, after its places were compared.
//!
//! All lines of main can be there and do nothing, such as after a `return` or in a
//! comment. No rule can tell that for each language, but a file that was in no
//! conflict has to be as Git has merged it. In one that was, lines that neither side
//! has may not be right before one of main.
//!
//! What this doesn't find, all in a file that was in conflict:
//! - new lines right after those of main, or before a line that both sides have,
//! - our own old value after main's one,
//! - our version of a line that main has replaced by a completely different one,
//! - our version of a line of main, if we have added one next to it that is more like
//!   the old one,
//! - a line of ours that is gone, also if main has the same one, as long as that one is
//!   still at its place. If they are directly below each other, only their number
//!   counts, since the text is the same whichever one is gone,
//! - a bracket of main that is at another line, or gone next to other changes.
//!
//! And two things in other files:
//! - A new file asks only if it has something that main has deleted, though it can
//!   also be read in the place of another one.
//! - A deleted line that is back there asks only as main had it, not in our version,
//!   and only with 4 words and signs or more. `debug: true` has 3 and is in many
//!   files, see `returned`.

use std::path::Path;
use std::time::Instant;

use super::changed_files::found;
use super::differ::Change;
use super::hunks::{Hunk, Lines, Part, has_conflict, lines, with_side};
use super::in_place;
use super::line_ends::{self, Text};
use super::missing::Found;
use super::place::Lacks;
use super::returned::add;
use super::solution::{Report, Solution, Whole};
use super::text_lines::{Alignment, Counts, aligned, is_quiet, key, more_in};
use super::traces::traces;
use super::versions::Sides;

/// A file in conflict on each side, and its solution.
struct Texts<'a> {
    base: Text<'a>,
    main: Text<'a>,
    ours: Text<'a>,
    now: Text<'a>,
    expected: Counts<'a>,
}

impl Solution {
    /// A file in conflict.
    pub fn look_at_whole_conflict<'a>(&'a self, path: &'a Path, report: &mut Report<'a>) {
        let after = self.after(path);
        if self.now.get(after) == self.in_main(path) {
            return;
        }
        let Some(texts) = self.texts_of(path, after) else {
            return;
        };
        let is_done = look_at_ends(after, &texts, report)
            .and_then(|()| look_at_versions(after, &texts, report))
            .and_then(|()| look_at_lines(after, &texts, report));
        if is_done.is_none() {
            report.whole(after, Whole::TooLong);
        }
    }

    /// `None` if main has no such file, or if it is no text.
    fn texts_of<'a>(&'a self, path: &'a Path, after: &'a Path) -> Option<Texts<'a>> {
        let parts = self.parts(path);
        let side = |text: Option<&'a [u8]>, side: for<'b> fn(&'b Hunk<'a>) -> &'b Lines<'a>| {
            let marked = || has_conflict(&parts).then(|| with_side(&parts, side));
            text.map(Text::of).or_else(|| marked().map(Text::of_lines))
        };
        let main = self.in_main(path).filter(|main| main.is_file());
        let main = main.and_then(|main| self.content(&main.id));
        let main = side(main, |hunk| &hunk.main)?;
        let ours = self.text(&self.ours, self.before_main(path));
        let ours = side(ours, |hunk| &hunk.ours).unwrap_or_default();
        let now = self.now.get(after).map(|_| self.text(&self.now, after));
        Some(Texts {
            expected: expected(&parts),
            base: Text::of(self.base_text(path).unwrap_or_default()),
            now: Text::of(now.unwrap_or(Some(b""))?),
            main,
            ours,
        })
    }

    /// A file that was in no conflict, and that isn't as Git has merged it.
    pub fn look_besides<'a>(&'a self, edit: &'a Change, report: &mut Report<'a>) {
        let path = edit.path.as_path();
        let old = edit.old_path.as_deref().unwrap_or(path);
        // If something is missing under the old name, that says where the file is now.
        let is_new = !edit.was_there() || (old != path && report.is_told(old));
        if is_new || self.conflicts.contains(path) || self.conflicts.contains(old) {
            return;
        }
        if edit.is_there() && edit.kind != edit.old_kind && !report.is_whole_told(path) {
            report.besides(path, Vec::new());
        }
        let is_told = report.is_told(path);
        let texts = (self.text(&self.clean, old), self.text(&self.now, path));
        let (Some(clean), Some(now)) = texts else {
            if !is_told {
                report.besides(path, Vec::new());
            }
            return;
        };
        let (clean, now) = (lines(clean), lines(now));
        let Some(alignment) = between(&clean, &now, report.until) else {
            report.whole(path, Whole::TooLong);
            return;
        };
        // What is told already isn't told again.
        let mut added = report.lines(path, |lacks| &lacks.added);
        let mut removed = report.lines(path, |lacks| &lacks.removed);
        let mut places = Vec::new();
        for (old, new) in alignment.gaps() {
            let line = new.start + 1;
            let lines = |lines: &[&'a [u8]], told: &mut Counts<'a>| {
                let lines = lines.iter().copied();
                lines.filter(|line| told.take(key(line)) == 0).collect()
            };
            let lacks = Lacks {
                added: lines(&clean[old], &mut added),
                removed: lines(&now[new], &mut removed),
                ..Lacks::default()
            };
            places.push(found(line, false, lacks));
        }
        places.retain(|place| !place.lacks.is_empty());
        let mut lines = places
            .iter()
            .flat_map(|place| place.lacks.added.iter().chain(&place.lacks.removed));
        // Brackets of a loss aren't told with it.
        if !is_told || lines.any(|line| !is_quiet(line)) {
            report.besides(path, places);
        }
    }
}

/// The lines as if each conflict had all that main adds to it. Without a mark, the
/// text is that of one side only, and tells nothing.
fn expected<'a>(parts: &[Part<'a>]) -> Counts<'a> {
    let mut all = Counts::default();
    let parts = if has_conflict(parts) { parts } else { &[] };
    for part in parts {
        match part {
            Part::Clean(lines) => all.add(lines.iter().map(|line| key(line))),
            Part::Conflict(hunk) => {
                all.add(more_in(&hunk.main, &hunk.base).into_iter().map(key));
            }
        }
    }
    all
}

fn look_at_ends<'a>(path: &'a Path, texts: &Texts<'a>, report: &mut Report<'a>) -> Option<()> {
    let sides = line_ends::Sides {
        base: &texts.base,
        main: &texts.main,
        ours: &texts.ours,
        now: &texts.now,
        replaced: &report.lines(path, |lacks| &lacks.replaced),
    };
    if sides.has_lost(report.until)? {
        report.whole(path, Whole::LineEnds);
    }
    Some(())
}

/// Our versions of lines that main has deleted, wherever they are now.
fn look_at_versions<'a>(path: &'a Path, texts: &Texts<'a>, report: &mut Report<'a>) -> Option<()> {
    let Texts {
        base, main, ours, ..
    } = texts;
    let [by_main, by_us] = [main, ours].map(|side| base.to(side, report.until));
    let sides = Sides {
        base: &base.lines,
        main: &main.lines,
        ours: &ours.lines,
        by_main: &by_main?.gaps(),
        by_us: &by_us?.gaps(),
    };
    let versions = sides.of_deleted(report.until)?;
    let versions = versions.iter().flat_map(|versions| &versions.ours);
    let versions: Lines<'a> = versions.map(|at| ours.lines[*at]).collect();
    let by_us = more_in(&more_in(&ours.lines, &base.lines), &versions);
    let versions = versions.iter().map(|line| key(line)).collect();
    let told = report.lines(path, |lacks| &lacks.removed);
    let now = &texts.now.lines;
    let mut found = Vec::new();
    for at in traces(&versions, [&main.lines, &by_us], now, report.until)? {
        if told.get(key(now[at])) == 0 {
            add(&mut found, at + 1, now[at]);
        }
    }
    for found in found {
        report.place(path, Some(found));
    }
    Some(())
}

/// Lines of main that the solution doesn't have as often as it needs them, and new
/// ones right before one of main.
fn look_at_lines<'a>(path: &'a Path, texts: &Texts<'a>, report: &mut Report<'a>) -> Option<()> {
    let Texts {
        main,
        ours,
        now,
        expected,
        ..
    } = texts;
    look_at_places(path, texts, report)?;
    let to_main = main.to(now, report.until)?;
    let to_ours = ours.to(now, report.until)?;
    let [in_main, in_ours, in_now] = [main, ours, now].map(|text| Counts::of_lines(&text.lines));
    let (main, now) = (&main.lines, &now.lines);
    let replaced = report.lines(path, |lacks| &lacks.replaced);

    let mut left = in_now.clone();
    let mut told = report.lines(path, |lacks| &lacks.added);
    let mut seen = Counts::default();
    let mut line = 1;
    let mut gone = Vec::new();
    for (at, text) in main.iter().enumerate() {
        if let Some(now) = to_main.new[at] {
            line = now + 2;
        }
        let key = key(text);
        seen.add([key]);
        let needed = in_ours.get(key).max(expected.get(key));
        let is_needed = seen.get(key) + replaced.get(key) <= needed;
        if is_needed && !is_quiet(text) && left.take(key) == 0 && told.take(key) == 0 {
            let lacks = Lacks {
                added: vec![*text],
                ..Lacks::default()
            };
            gone.push(found(line, false, lacks));
        }
    }
    for found in gone {
        report.place(path, Some(found));
    }

    let mut joined = report.lines(path, |lacks| &lacks.joined);
    let mut new: Vec<usize> = Vec::new();
    let mut places: Vec<Found<'a>> = Vec::new();
    for (at, text) in now.iter().enumerate() {
        if is_quiet(text) {
            continue;
        }
        // A line that only we have can be at another place.
        let word = key(text);
        let is_ours = in_main.get(word) == 0 && in_now.get(word) <= in_ours.get(word);
        let is_ours = is_ours || to_ours.old[at].is_some();
        let sides = (to_main.old[at].is_some(), is_ours);
        match sides {
            (true, true) => new.clear(),
            (false, true) => {}
            (false, false) if joined.take(word) == 0 => new.push(at),
            (_, false) => {
                for at in new.drain(..) {
                    add(&mut places, at + 1, now[at]);
                }
            }
        }
    }
    if !places.is_empty() {
        report.besides(path, places);
    }
    (Instant::now() < report.until).then_some(())
}

/// Lines of main that aren't where main has them, and lines that are where main has
/// deleted them.
fn look_at_places<'a>(path: &'a Path, texts: &Texts<'a>, report: &mut Report<'a>) -> Option<()> {
    let sides = in_place::Sides {
        base: &texts.base.lines,
        main: &texts.main.lines,
        ours: &texts.ours.lines,
        now: &texts.now.lines,
        joined: report.joined(path),
    };
    let misplaced = sides.misplaced(report.until)?;
    let mut told = report.lines(path, |lacks| &lacks.added);
    for (at, line) in misplaced.gone {
        let text = texts.main.lines[at];
        if told.take(key(text)) == 0 {
            let lacks = Lacks {
                added: vec![text],
                ..Lacks::default()
            };
            report.place(path, Some(found(line, false, lacks)));
        }
    }
    let mut told = report.lines(path, |lacks| &lacks.removed);
    let mut back = Vec::new();
    for at in misplaced.back {
        let text = texts.now.lines[at];
        if told.take(key(text)) == 0 {
            add(&mut back, at + 1, text);
        }
    }
    for found in back {
        report.place(path, Some(found));
    }
    Some(())
}

fn between(old: &Lines<'_>, new: &Lines<'_>, until: Instant) -> Option<Alignment> {
    let [old, new] = [old, new].map(|lines| {
        let keys = lines.iter().map(|line| key(line));
        keys.collect::<Vec<_>>()
    });
    aligned(&old, &new, until)
}
