//! Looks at one file of the solution of a merge, see `solution`.

use std::path::Path;

use super::differ::{Change, LINK};
use super::hunks::{Lines, Part, has_conflict, lines, parts, with_side};
use super::listing::Entry;
use super::missing::Found;
use super::place::{Lacks, Place, places};
use super::solution::{Report, Solution, Whole};
use super::text_lines::{aligned, is_quiet, key, more_in};

impl Solution {
    /// A file that both sides had changed.
    pub fn look_at_conflict<'a>(&'a self, path: &'a Path, report: &mut Report<'a>) {
        let after = self.after(path);
        let (main, now) = (self.in_main(path), self.now.get(after));
        if let (Some(main), Some(now)) = (main, now)
            && main.id == now.id
        {
            self.look_at_kind(path, after, report);
            return;
        }
        let parts = self.parts(path);
        if has_conflict(&parts) {
            self.look_at_places(path, after, &parts, report);
            return;
        }
        match (main, now, self.merged.get(path)) {
            // Git has made up this name, for a file in the place of a folder.
            (None, None, Some(_)) if !self.ours.contains_key(path) => {
                if !self.put_aside.contains(path) {
                    report.whole(path, Whole::Content);
                }
            }
            (None, None, _) => {}
            (None, Some(_), _) => report.whole(after, Whole::Deletion),
            (Some(main), _, _) => self.look_at_whole(path, main, report),
        }
    }

    /// Whether Git has merged the text, so that only something else is in conflict.
    pub fn is_merged(&self, path: &Path) -> bool {
        self.text(&self.merged, path).is_some() && self.ours.contains_key(path)
    }

    /// Whether it has main's rights, or is a link as in main. Only we can have changed
    /// that, and then it is as we have it.
    fn look_at_kind<'a>(&'a self, path: &Path, after: &'a Path, report: &mut Report<'a>) {
        let (Some(main), Some(now)) = (self.in_main(path), self.now.get(after)) else {
            return;
        };
        let change = self.by_main_since_base(path);
        let is_by_main = change.is_none_or(|change| change.old_kind != main.kind);
        let ours = self.ours.get(self.before_main(path));
        let is_ours = !is_by_main && ours.is_some_and(|ours| ours.kind == now.kind);
        if now.kind != main.kind && !is_ours {
            report.whole(after, Whole::Kind);
        }
    }

    /// A file in conflict without marks, such as one that we have deleted.
    fn look_at_whole<'a>(&'a self, path: &'a Path, main: &Entry, report: &mut Report<'a>) {
        let after = self.after(path);
        let now = self.now.get(after);
        self.look_at_kind(path, after, report);
        if now.is_some() && self.is_merged(path) {
            // The text is compared like all others.
            return;
        }
        let text = |entries, path, entry: Option<&Entry>| {
            let is_empty = entry.is_none().then_some(&b""[..]);
            is_empty.or_else(|| self.text(entries, path))
        };
        let texts = (
            self.base_text(path),
            self.content(&main.id).filter(|_| main.is_file()),
            text(&self.ours, path, self.ours.get(path)),
            text(&self.now, after, now),
        );
        let (Some(base), Some(main_text), Some(ours), Some(now_text)) = texts else {
            // It isn't main's, and nobody can tell what is in it.
            report.whole(after, Whole::Content);
            if now.is_some_and(|now| now.kind != main.kind) {
                report.whole(after, Whole::Kind);
            }
            return;
        };
        if main_text.is_empty() && now.is_none() {
            report.whole(after, Whole::Content);
        }
        let place = Place {
            base: lines(base),
            main: lines(main_text),
            ours: lines(ours),
            now: lines(now_text),
        };
        let lacks = place.lacks(report.until);
        report.place(after, lacks.map(|lacks| found(1, true, lacks)));
    }

    fn look_at_places<'a>(
        &'a self,
        path: &'a Path,
        after: &'a Path,
        parts: &[Part<'a>],
        report: &mut Report<'a>,
    ) {
        self.look_at_kind(path, after, report);
        let text = match self.now.get(after) {
            None => Some(&b""[..]),
            Some(_) => self.text(&self.now, after),
        };
        let Some(text) = text else {
            report.whole(after, Whole::Content);
            return;
        };
        let Some(places) = places(parts, &lines(text), report.until) else {
            report.whole(after, Whole::TooLong);
            return;
        };
        for (line, place) in places {
            let lacks = place.lacks(report.until);
            report.place(after, lacks.map(|lacks| found(line, true, lacks)));
        }
    }

    /// A file to which main's other changes add something, once they are merged
    /// into the solution again.
    pub fn look_at_change<'a>(&'a self, change: &'a Change, report: &mut Report<'a>) {
        let path = change.path.as_path();
        if !change.is_there() {
            report.whole(path, Whole::Deletion);
        } else if !change.was_there() {
            self.look_at_gone(change, report);
        } else {
            if change.kind != change.old_kind {
                report.whole(path, Whole::Kind);
            }
            if change.id != change.old_id {
                self.look_at_text(change, report);
            }
        }
    }

    /// The solution has no such file.
    fn look_at_gone<'a>(&'a self, change: &'a Change, report: &mut Report<'a>) {
        let path = change.path.as_path();
        let old = self.before_main(self.before_edits(path));
        let old = lines(self.text(&self.ours, old).unwrap_or_default());
        let text = self.content(&change.id).filter(|_| change.kind != LINK);
        let parts = parts(text.unwrap_or_default(), self.marks_again);
        let all = with_side(&parts, |hunk| &hunk.main);
        let mut added = more_in(&all, &old);
        added.retain(|line| !is_quiet(line));
        if added.is_empty() {
            report.whole(path, Whole::Content);
        }
        let lacks = Lacks {
            added,
            ..Lacks::default()
        };
        report.place(path, Some(found(1, false, lacks)));
    }

    fn look_at_text<'a>(&'a self, change: &'a Change, report: &mut Report<'a>) {
        let path = change.path.as_path();
        let (now, all) = (self.content(&change.old_id), self.content(&change.id));
        let (Some(now), Some(all)) = (now, all) else {
            report.whole(path, Whole::Content);
            return;
        };
        let (now, parts) = (lines(now), parts(all, self.marks_again));
        let mut line = 1;
        for part in &parts {
            match part {
                Part::Clean(lines) => line += lines.len(),
                Part::Conflict(hunk) => {
                    let place = Place {
                        base: hunk.base.clone(),
                        main: hunk.main.clone(),
                        ours: hunk.base.clone(),
                        now: hunk.ours.clone(),
                    };
                    let lacks = place.lacks(report.until);
                    report.place(path, lacks.map(|lacks| found(line, false, lacks)));
                    line += hunk.ours.len();
                }
            }
        }
        let all = with_side(&parts, |hunk| &hunk.ours);
        self.look_at_rest(change, [&now, &all], report);
    }

    /// What Git has added without a conflict.
    fn look_at_rest<'a>(
        &'a self,
        change: &'a Change,
        [now, all]: [&Lines<'a>; 2],
        report: &mut Report<'a>,
    ) {
        let path = change.path.as_path();
        let [now_keys, all_keys] = [now, all].map(|lines| {
            let keys = lines.iter().map(|line| key(line));
            keys.collect::<Vec<_>>()
        });
        if now_keys == all_keys {
            // The last line can have no end, which the lines don't tell.
            let before = self.ours.get(self.before_main(self.before_edits(path)));
            let is_as_before = before.is_some_and(|ours| ours.id == change.old_id);
            if now != all || (is_as_before && !self.conflicts.contains(path)) {
                report.whole(path, Whole::LineEnds);
            }
            return;
        }
        let Some(alignment) = aligned(&now_keys, &all_keys, report.until) else {
            report.whole(path, Whole::TooLong);
            return;
        };
        let mut same = alignment.new.iter().zip(now);
        if same.any(|(at, line)| at.is_some_and(|at| all[at] != *line)) {
            report.whole(path, Whole::LineEnds);
        }
        for (old, new) in alignment.gaps() {
            let start = old.start + 1;
            let lacks = Lacks {
                added: all[new].to_vec(),
                removed: now[old].to_vec(),
                ..Lacks::default()
            };
            report.place(path, Some(found(start, false, lacks.without_quiet())));
        }
    }
}

pub(super) fn found(line: usize, was_in_conflict: bool, lacks: Lacks<'_>) -> Found<'_> {
    Found {
        line,
        was_in_conflict,
        lacks,
    }
}
