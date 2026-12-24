//! Looks at one file of the solution of a merge, see `solution`.

use std::path::Path;

use super::differ::{Change, LINK};
use super::hunks::{Hunk, Lines, Part, has_conflict, lines, parts, with_side};
use super::lacking::Content;
use super::listing::Entry;
use super::missing::Found;
use super::place::{InFile, Lacks, Place};
use super::solution::{Report, Solution, Whole};
use super::text_lines::{differences, has_words, more_in, plain, regions};

impl Solution {
    /// A file that both sides had changed.
    pub fn look_at_conflict<'a>(&'a self, path: &'a Path, report: &mut Report<'a>) {
        let after = self.after(path);
        let (main, now) = (self.main.get(path), self.now.get(after));
        if main.is_some() && main == now {
            return;
        }
        let parts = self.parts(path);
        if has_conflict(&parts) {
            self.look_at_places(path, after, &parts, report);
            return;
        }
        match (main, now, self.merged.get(path)) {
            // Git has made up this name, for a file in the place of a folder.
            (None, None, Some(merged)) if !self.ours.contains_key(path) => {
                if !self.has_come(&merged.id) && !self.all_ours.has(&merged.id) {
                    report.whole(path, Whole::Content);
                }
            }
            (None, None, _) => {}
            (None, Some(_), _) => report.whole(after, Whole::Deletion),
            (Some(main), _, _) => self.look_at_whole(path, main, report),
        }
    }

    /// A file in conflict without marks, such as one that we have deleted.
    fn look_at_whole<'a>(&'a self, path: &'a Path, main: &Entry, report: &mut Report<'a>) {
        let after = self.after(path);
        let now = self.now.get(after);
        let ours = self.ours.get(path);
        let is_merged = self.text(&self.merged, path).is_some() && ours.is_some();
        if let (Some(now), Some(ours), true) = (now, ours, is_merged) {
            // The text is merged, so it is compared like all others.
            if ours.kind != main.kind && now.kind != main.kind {
                report.whole(after, Whole::Kind);
            }
            return;
        }
        let change = self.since_base.iter().find(|change| change.path == path);
        let old = change.filter(|change| change.was_there());
        let old = old.map(|change| self.content(&change.old_id));
        let is_empty = |entry: Option<&Entry>| entry.is_none().then_some(&b""[..]);
        let base = old.unwrap_or(Some(b""));
        let main_text = self.text(&self.main, path);
        let ours_text = is_empty(ours).or_else(|| self.text(&self.ours, path));
        let now_text = is_empty(now).or_else(|| self.text(&self.now, after));
        let (Some(base), Some(main_text), Some(ours_text), Some(now_text)) =
            (base, main_text, ours_text, now_text)
        else {
            let is_decided = now.is_some() && now != ours && !self.is_too_big(now);
            if !is_decided {
                report.whole(after, Whole::Content);
            }
            return;
        };
        let place = Place {
            base: &lines(base),
            main: &lines(main_text),
            ours: &lines(ours_text),
            now: &lines(now_text),
        };
        let file = self.in_file(path, after);
        let lacks = place.lacks(&file, &mut report.elsewhere, report.until);
        let is_nothing = main_text.is_empty() && now.is_none();
        if is_nothing {
            report.whole(after, Whole::Content);
        }
        report.place(after, lacks.map(|lacks| in_conflict(1, lacks)));
    }

    fn is_too_big(&self, entry: Option<&Entry>) -> bool {
        let content = entry.and_then(|entry| self.texts.get(&entry.id));
        matches!(content, Some(Content::TooBig))
    }

    fn look_at_places<'a>(
        &'a self,
        path: &'a Path,
        after: &'a Path,
        parts: &[Part<'a>],
        report: &mut Report<'a>,
    ) {
        let now = self.now.get(after);
        let text = if now.is_none() {
            Some(&b""[..])
        } else {
            self.text(&self.now, after)
        };
        let Some(text) = text else {
            report.whole(after, Whole::Content);
            return;
        };
        let kind = |entry: Option<&'a Entry>| entry.map(|entry| entry.kind.as_str());
        let kinds = [&self.ours, &self.main].map(|entries| kind(entries.get(path)));
        let is_new = |change: &Change| change.path == path && !change.was_there();
        let both_new = self.since_base.iter().any(is_new);
        if both_new && kinds[0] != kinds[1] && now.is_some() && kind(now) != kinds[1] {
            report.whole(after, Whole::Kind);
        }
        let now = lines(text);
        let Some(regions) = regions(parts, &now, report.until) else {
            report.whole(after, Whole::Content);
            return;
        };
        let file = self.in_file(path, after);
        for (hunk, region) in hunks(parts).zip(regions) {
            let place = Place {
                base: &hunk.base,
                main: &hunk.main,
                ours: &hunk.ours,
                now: &now[region.clone()],
            };
            let lacks = place.lacks(&file, &mut report.elsewhere, report.until);
            report.place(
                after,
                lacks.map(|lacks| in_conflict(region.start + 1, lacks)),
            );
        }
    }

    /// A file to which main's other changes add something, once they are merged
    /// into the solution again.
    pub fn look_at_change<'a>(&'a self, change: &'a Change, report: &mut Report<'a>) {
        let path = change.path.as_path();
        let before = self.before_edits(path);
        if !change.is_there() {
            report.whole(path, Whole::Deletion);
        } else if !change.was_there() {
            self.look_at_gone(change, before, report);
        } else {
            if change.kind != change.old_kind {
                report.whole(path, Whole::Kind);
            }
            if change.id != change.old_id {
                self.look_at_text(change, before, report);
            }
        }
    }

    /// Whether the solution has given another name to exactly this file.
    fn has_come(&self, id: &str) -> bool {
        let is_empty = self.content(id).is_some_and(<[u8]>::is_empty);
        let is_new = |edit: &Change| edit.old_path.is_some() || edit.old_id != id;
        !is_empty && self.edits.iter().any(|edit| edit.id == id && is_new(edit))
    }

    /// The solution has no such file.
    fn look_at_gone<'a>(&'a self, change: &'a Change, before: &'a Path, report: &mut Report<'a>) {
        let path = change.path.as_path();
        if self.has_come(&change.id) {
            return;
        }
        let old = self.before_main(before);
        let old = self.text(&self.ours, old).unwrap_or_default();
        let text = self.content(&change.id);
        let Some(text) = text.filter(|_| change.kind != LINK) else {
            report.whole(path, Whole::Content);
            return;
        };
        let new = more_in(&lines(text), &lines(old));
        let had_words = new.iter().any(|line| has_words(line));
        let new = report.elsewhere.without_moved(new, path);
        if new.iter().any(|line| has_words(line)) {
            let lacks = Lacks {
                added: new,
                removed: Vec::new(),
            };
            report.place(path, Some(in_no_conflict(1, lacks)));
        } else if !had_words {
            report.whole(path, Whole::Content);
        }
    }

    fn look_at_text<'a>(&'a self, change: &'a Change, before: &'a Path, report: &mut Report<'a>) {
        let path = change.path.as_path();
        let (now, all) = (self.content(&change.old_id), self.content(&change.id));
        let (Some(now), Some(all)) = (now, all) else {
            report.whole(path, Whole::Content);
            return;
        };
        let (now, parts) = (lines(now), parts(all));
        let file = self.in_file(before, path);
        let mut line = 1;
        for part in &parts {
            match part {
                Part::Clean(lines) => line += lines.len(),
                Part::Conflict(hunk) => {
                    let place = Place {
                        base: &hunk.base,
                        main: &hunk.main,
                        ours: &hunk.base,
                        now: &hunk.ours,
                    };
                    let lacks = place.lacks(&file, &mut report.elsewhere, report.until);
                    report.place(path, lacks.map(|lacks| in_no_conflict(line, lacks)));
                    line += hunk.ours.len();
                }
            }
        }
        let all = with_side(&parts, |hunk| &hunk.ours);
        let before = self.ours.get(self.before_main(before));
        let is_as_before = before.is_some_and(|ours| ours.id == change.old_id);
        self.look_at_rest(path, [&now, &all], (&file, is_as_before), report);
    }

    /// What Git has added without a conflict.
    fn look_at_rest<'a>(
        &'a self,
        path: &'a Path,
        [now, all]: [&Lines<'a>; 2],
        (file, is_as_before): (&InFile, bool),
        report: &mut Report<'a>,
    ) {
        let without_end = |lines: &Lines<'a>| {
            let lines = lines
                .iter()
                .map(|line| line.strip_suffix(b"\r").unwrap_or(line));
            lines.collect::<Vec<_>>()
        };
        if without_end(now) == without_end(all) {
            if now != all || (is_as_before && !self.conflicts.contains(path)) {
                report.whole(path, Whole::LineEnds);
            }
            return;
        }
        let Some(gaps) = differences(now, all, report.until) else {
            report.whole(path, Whole::Content);
            return;
        };
        for (old, new) in gaps {
            let start = old.start + 1;
            let (removed, added) = (&now[old], &all[new]);
            let mut lacks = Lacks {
                added: added.to_vec(),
                removed: removed.to_vec(),
            };
            let had_words = lacks.has_words();
            lacks.added.retain(|line| !file.has_new(&plain(line)));
            lacks.added = report.elsewhere.without_moved(lacks.added, path);
            lacks.removed.retain(|line| {
                let line = plain(line);
                file.now.get(&line) > file.main.get(&line)
            });
            let is_blank = !had_words && lacks.is_blank();
            if lacks.has_words() || (!had_words && (!is_blank || is_as_before)) {
                report.place(path, Some(in_no_conflict(start, lacks)));
            }
        }
    }
}

fn hunks<'a, 'b>(parts: &'b [Part<'a>]) -> impl Iterator<Item = &'b Hunk<'a>> {
    parts.iter().filter_map(|part| match part {
        Part::Conflict(hunk) => Some(hunk),
        Part::Clean(_) => None,
    })
}

fn in_conflict(line: usize, lacks: Lacks<'_>) -> Found<'_> {
    Found {
        line,
        was_in_conflict: true,
        lacks,
    }
}

fn in_no_conflict(line: usize, lacks: Lacks<'_>) -> Found<'_> {
    Found {
        line,
        was_in_conflict: false,
        lacks,
    }
}
