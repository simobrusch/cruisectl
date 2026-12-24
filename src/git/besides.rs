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
//! - a bracket of main that is at another line, or gone next to other changes.
//!
//! And a new file asks only if it has something that main has deleted, though it
//! can also be read in the place of another one.

use std::path::Path;
use std::time::Instant;

use super::changed_files::found;
use super::differ::Change;
use super::hunks::{Hunk, Lines, Part, has_conflict, lines, with_side};
use super::missing::Found;
use super::place::Lacks;
use super::returned::add;
use super::solution::{Report, Solution, Whole};
use super::text_lines::{Alignment, Counts, aligned, is_quiet, key, more_in};

/// A file in conflict on each side, and its solution.
struct Texts<'a> {
    main: Lines<'a>,
    ours: Lines<'a>,
    now: Lines<'a>,
    /// How often each line of main is there if none is lost.
    needed: Counts<'a>,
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
        let is_done = self
            .look_at_ends(path, &texts, report)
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
            text.map(lines).or_else(marked)
        };
        let main = self.in_main(path).filter(|main| main.is_file());
        let main = main.and_then(|main| self.content(&main.id));
        let main = side(main, |hunk| &hunk.main)?;
        let ours = self.text(&self.ours, self.before_main(path));
        let ours = side(ours, |hunk| &hunk.ours).unwrap_or_default();
        let now = self.now.get(after).map(|_| self.text(&self.now, after));
        Some(Texts {
            needed: needed(&main, &ours, &parts),
            now: lines(now.unwrap_or(Some(b""))?),
            main,
            ours,
        })
    }

    /// Main has changed only the end of a line, and the solution has another one.
    fn look_at_ends<'a>(
        &'a self,
        path: &'a Path,
        texts: &Texts<'a>,
        report: &mut Report<'a>,
    ) -> Option<()> {
        let base = lines(self.base_text(path).unwrap_or_default());
        let to_main = between(&base, &texts.main, report.until)?;
        let is_changed = |at: usize| to_main.old[at].is_some_and(|old| base[old] != texts.main[at]);
        let changed: Vec<usize> = (0..texts.main.len()).filter(|at| is_changed(*at)).collect();
        if changed.is_empty() {
            return Some(());
        }
        let to_now = between(&texts.main, &texts.now, report.until)?;
        let end = |line: &'a [u8]| &line[key(line).len()..];
        let is_lost = |at: usize| match to_now.new[at] {
            Some(now) => texts.now[now] != texts.main[at],
            None => {
                // We have changed the line too, and it is somewhere in this place.
                let before = to_now.new[..at].iter().rev().find_map(|now| *now);
                let after = to_now.new[at..].iter().find_map(|now| *now);
                let place = before.map_or(0, |at| at + 1)..after.unwrap_or(texts.now.len());
                let mut ends = texts.now[place.clone()].iter().map(|line| end(line));
                !place.is_empty() && ends.all(|now| now != end(texts.main[at]))
            }
        };
        if changed.into_iter().any(is_lost) {
            report.whole(self.after(path), Whole::LineEnds);
        }
        Some(())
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

/// Lines that both sides have, and those that main adds in a conflict to others that
/// are the same.
fn needed<'a>(main: &Lines<'a>, ours: &Lines<'a>, parts: &[Part<'a>]) -> Counts<'a> {
    let (mut clean, mut in_hunks, mut new) = <(Counts<'_>, Counts<'_>, Counts<'_>)>::default();
    // Without a mark, it is the text of one side only.
    let parts = if has_conflict(parts) { parts } else { &[] };
    for part in parts {
        match part {
            Part::Clean(lines) => clean.add(lines.iter().map(|line| key(line))),
            Part::Conflict(hunk) => {
                in_hunks.add(hunk.main.iter().map(|line| key(line)));
                new.add(more_in(&hunk.main, &hunk.base).into_iter().map(key));
            }
        }
    }
    let ours = Counts::of_lines(ours);
    let of_main = Counts::of_lines(main);
    let lines = of_main.iter().flat_map(|(line, count)| {
        // What only we have added isn't main's.
        let clean = clean
            .get(line)
            .min(count.saturating_sub(in_hunks.get(line)));
        let needed = ours.get(line).min(count).max(clean + new.get(line));
        std::iter::repeat_n(line, needed)
    });
    Counts::of(lines)
}

/// Lines of main that the solution doesn't have as often as it needs them, and new
/// ones right before one of main.
fn look_at_lines<'a>(path: &'a Path, texts: &Texts<'a>, report: &mut Report<'a>) -> Option<()> {
    let Texts {
        main,
        ours,
        now,
        needed,
    } = texts;
    let to_main = between(main, now, report.until)?;
    let to_ours = between(ours, now, report.until)?;
    let [in_main, in_ours, in_now] = [main, ours, now].map(|lines| Counts::of_lines(lines));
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
        let is_needed = seen.get(key) + replaced.get(key) <= needed.get(key);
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

fn between(old: &Lines<'_>, new: &Lines<'_>, until: Instant) -> Option<Alignment> {
    let [old, new] = [old, new].map(|lines| {
        let keys = lines.iter().map(|line| key(line));
        keys.collect::<Vec<_>>()
    });
    aligned(&old, &new, until)
}
