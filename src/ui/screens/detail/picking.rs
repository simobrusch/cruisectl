//! Folding the files and the conversations of a pull request, and selecting lines.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::RangeInclusive;

use super::doc::{About, Doc};
use super::pager::Pager;
use super::review::{self, Folds};
use super::subject::Subject;
use super::{Detail, Prepared, Tab, changes, words};
use crate::domain::{
    ChangeBody, Changes, FileChange, LineRemark, PrId, Remark, Row, Snapshot, Talk, Thread,
};
use crate::ui::Cmd;
use crate::ui::app::Effect;
use crate::ui::forms::review::{Seen, Wish};
use crate::ui::forms::text::{Said, step};
use crate::ui::forms::{self, Wanted};

const NO_CODE: &str = "Go to a line of code first.";
const TOO_FAR: &str = "Select lines of one part of a file. A note can't be about more.";

/// What the user picked in the changes.
#[derive(Default)]
pub(super) struct Picked {
    /// The paths of the files that show only their names.
    folded: BTreeMap<PrId, BTreeSet<String>>,
    folds: BTreeMap<PrId, Folds>,
    /// The other end of the selection than the cursor. It ends with the lines
    /// that the user saw, so it never means others.
    from: Option<Pager>,
}

impl Picked {
    pub fn folded(&self, pr: &PrId) -> Option<&BTreeSet<String>> {
        self.folded.get(pr)
    }

    pub fn folds(&self, pr: &PrId) -> Option<&Folds> {
        self.folds.get(pr)
    }

    /// `false` if nothing was selected.
    pub fn end_selection(&mut self) -> bool {
        self.from.take().is_some()
    }
}

impl Detail {
    /// Whether the command is one for the changes, at a place where it works.
    pub(super) fn picks(&self, cmd: Cmd, subject: &Subject) -> bool {
        match cmd {
            Cmd::Open if self.tab == Tab::Review => self.thread_at_cursor(subject).is_some(),
            Cmd::Open => matches!(
                self.about_cursor(subject),
                Some(About::Listed(_) | About::File(_) | About::Line { .. })
            ),
            Cmd::SelectLines | Cmd::Copy => {
                self.picked.from.is_some()
                    || matches!(self.about_cursor(subject), Some(About::Line { .. }))
            }
            _ => false,
        }
    }

    /// Why one of these commands does nothing here.
    pub(super) fn why_not_picked(&self) -> &'static str {
        if self.tab == Tab::Changes {
            NO_CODE
        } else {
            "Use this in the Changes tab or an open terminal."
        }
    }

    /// What `Enter` does in the changes and on a run, for a hint.
    pub fn name_of_open(&self, s: &Snapshot) -> Option<&'static str> {
        self.name_of_logs(s).or_else(|| self.name_of_file(s))
    }

    /// The screen with the logs of the run under the cursor, if it has one.
    pub(super) fn name_of_logs(&self, s: &Snapshot) -> Option<&'static str> {
        let wanted = forms::wanted(Cmd::Open, &self.form_place(s), s);
        let Some(Wanted::Failure(id)) = wanted else {
            return None;
        };
        let run = s.runs.iter().find(|run| run.id == id)?;
        let has_failed = run.state.has_failed();
        Some(if has_failed { "Reason" } else { "Logs" })
    }

    fn name_of_file(&self, s: &Snapshot) -> Option<&'static str> {
        let subject = Subject::find(&self.item, s)?;
        if let Some((thread, _)) = self.thread_at_cursor(&subject) {
            let is_folded = review::is_folded(thread, self.folds());
            return Some(if is_folded { "Unfold" } else { "Fold" });
        }
        match self.about_cursor(&subject)? {
            About::Listed(_) => Some("Go to the file"),
            About::File(_) | About::Line { .. } => {
                let file = self.file_at_cursor(&subject)?;
                let is_folded = self.is_folded(&file.path);
                Some(if is_folded { "Unfold" } else { "Fold" })
            }
        }
    }

    /// Whether `Enter` folds something, goes to a file or shows logs.
    pub(in crate::ui) fn opens_file(&self, s: &Snapshot) -> bool {
        self.name_of_open(s).is_some()
    }

    pub(super) fn pick(&mut self, cmd: Cmd, subject: &Subject) -> Vec<Effect> {
        match cmd {
            Cmd::Open if self.tab == Tab::Review => self.turn_thread(subject),
            Cmd::Open => self.open_file(subject),
            Cmd::SelectLines if !self.picked.end_selection() => {
                let doc = self.doc(subject);
                let mut from = self.pagers[Tab::Changes.index()].clone();
                let index = from.index(&doc);
                from.go_to(&doc, index);
                self.picked.from = Some(from);
            }
            Cmd::Copy => {
                let lines = self.picked_lines(subject);
                let code: Vec<&str> = lines.iter().map(|(code, _)| *code).collect();
                let cut = lines.iter().filter(|(_, is_cut)| *is_cut).count();
                let notice = copied(&code, cut);
                let effect = Effect::Copy(code.join("\n"));
                self.picked.end_selection();
                self.notice = Some(notice);
                return vec![effect];
            }
            _ => {}
        }
        Vec::new()
    }

    /// Goes from the list to the file, or folds the one with the cursor.
    fn open_file(&mut self, subject: &Subject) {
        let Some(file) = self.file_at_cursor(subject) else {
            return;
        };
        let (path, part) = (file.path.clone(), changes::part(file));
        let is_listed = matches!(self.about_cursor(subject), Some(About::Listed(_)));
        if !is_listed && let Some(pr) = self.pr.clone() {
            self.picked.end_selection();
            let folded = self.picked.folded.entry(pr).or_default();
            if !folded.remove(&path) {
                folded.insert(path);
            }
            self.prepared = Prepared::default();
        }
        let doc = self.doc(subject);
        if let Some(row) = doc.start(&part) {
            self.pagers[Tab::Changes.index()].jump(&doc, row);
        }
    }

    /// Folds the conversation with the cursor, or shows all of it.
    fn turn_thread(&mut self, subject: &Subject) {
        let found = self.thread_at_cursor(subject).map(|(thread, _)| {
            let is_folded = review::is_folded(thread, self.folds());
            (thread.id.clone(), review::part_of(thread), is_folded)
        });
        let Some(((id, part, is_folded), pr)) = found.zip(self.pr.clone()) else {
            return;
        };
        let folds = self.picked.folds.entry(pr).or_default();
        folds.insert(id, !is_folded);
        self.prepared = Prepared::default();
        let doc = self.doc(subject);
        if let Some(row) = doc.start(&part) {
            self.pagers[Tab::Review.index()].jump(&doc, row);
        }
    }

    fn folds(&self) -> Option<&Folds> {
        self.picked.folds(self.pr.as_ref()?)
    }

    fn talk(&self) -> Option<&Talk> {
        let pr = self.pr.as_ref().filter(|_| self.tab == Tab::Review)?;
        self.looks.talk(pr)
    }

    /// Also the remark, if the cursor is on one.
    fn thread_at_cursor(&self, subject: &Subject) -> Option<(&Thread, Option<&Remark>)> {
        let talk = self.talk()?;
        let doc = self.doc(subject);
        let row = doc.rows.get(self.pagers[self.tab.index()].index(&doc))?;
        review::at_part(talk, &row.part)
    }

    /// What the keys for a remark are about. Above the remarks of a conversation, that is
    /// the first one that waits.
    pub(super) fn said_at_cursor(&self, s: &Snapshot) -> Option<Said> {
        let subject = Subject::find(&self.item, s)?;
        let (thread, remark) = self.thread_at_cursor(&subject)?;
        let mut remarks = thread.remarks.iter();
        let remark = remark
            .or_else(|| remarks.find(|remark| remark.open))
            .or(thread.remarks.first())?;
        let me = s.github_me.as_ref();
        Some(Said {
            thread: thread.id.clone(),
            kind: thread.kind,
            place: thread.place.clone(),
            is_resolved: thread.is_resolved,
            can: thread.can,
            seen: thread.remarks.iter().map(Remark::as_seen).collect(),
            remark: remark.clone(),
            is_mine: me.is_some_and(|me| me.id == remark.author.id),
            has_pending_review: self.talk()?.has_pending_review,
        })
    }

    /// What this key does to the remark under the cursor, for a hint. `None` if that is
    /// nothing.
    pub(in crate::ui) fn name_in_talk(&self, cmd: Cmd, s: &Snapshot) -> Option<&'static str> {
        let wanted = forms::wanted(cmd, &self.form_place(s), s)?;
        let Wanted::Text(_, wish, said) = wanted else {
            return None;
        };
        let step = step(wish, said.as_deref()).ok()?;
        Some(step.name())
    }

    /// How many files in front show only their names, so that a search misses
    /// what is in them.
    pub(super) fn folded_count(&self) -> usize {
        let changes = self.changes().filter(|_| self.tab == Tab::Changes);
        let files = changes.map_or(&[][..], |changes| &changes.files);
        files
            .iter()
            .filter(|file| self.is_folded(&file.path))
            .count()
    }

    /// A search has to see everything.
    pub(super) fn unfold_all(&mut self) {
        let Some(pr) = self.pr.clone() else {
            return;
        };
        if let Some(talk) = self.talk() {
            let folds = talk.threads.iter().map(|thread| (thread.id.clone(), false));
            let folds: Folds = folds.collect();
            if self.picked.folds.insert(pr, folds.clone()) != Some(folds) {
                self.prepared = Prepared::default();
            }
            return;
        }
        if self.tab != Tab::Changes {
            return;
        }
        let folded = self.picked.folded.remove(&pr);
        if folded.is_some_and(|paths| !paths.is_empty()) {
            self.prepared = Prepared::default();
        }
    }

    /// The selected rows of the open tab. Not all of them have to be code.
    pub(super) fn selection(&self, doc: &Doc) -> Option<RangeInclusive<usize>> {
        let from = self
            .picked
            .from
            .as_ref()
            .filter(|_| self.tab == Tab::Changes)?;
        let (from, to) = (from.index(doc), self.pagers[self.tab.index()].index(doc));
        Some(from.min(to)..=from.max(to))
    }

    /// The selected lines, or else the one with the cursor, and whether each was
    /// cut.
    fn picked_lines(&self, subject: &Subject) -> Vec<(&str, bool)> {
        let picked = self.picked_places(subject).into_iter();
        let lines = picked.filter_map(|about| self.line(about));
        lines.map(Row::code).collect()
    }

    /// What the selected rows stand for. A note below a line stands for that one too.
    fn picked_places(&self, subject: &Subject) -> Vec<About> {
        let doc = self.doc(subject);
        let at = self.pagers[Tab::Changes.index()].index(&doc);
        let rows = self.selection(&doc).unwrap_or(at..=at);
        let rows = doc.rows.get(rows).unwrap_or_default();
        let mut places: Vec<About> = rows.iter().filter_map(|row| row.about).collect();
        places.dedup();
        places
    }

    /// What a review or a note here is about. `None` if no changes are in front.
    pub(super) fn seen_at_cursor(&self, s: &Snapshot) -> Option<Seen> {
        let subject = Subject::find(&self.item, s)?;
        let changes = self.changes().filter(|_| self.tab == Tab::Changes)?;
        Some(Seen {
            head: changes.head.clone(),
            lines: self.note_at_cursor(changes, &subject),
        })
    }

    fn note_at_cursor(
        &self,
        changes: &Changes,
        subject: &Subject,
    ) -> Result<LineRemark, &'static str> {
        let places = self.picked_places(subject).into_iter();
        let lines = places.filter_map(|about| match about {
            About::Line { file, hunk, .. } => Some(((file, hunk), self.line(about)?)),
            _ => None,
        });
        let (parts, rows): (Vec<_>, Vec<_>) = lines.unzip();
        let first = parts.first().ok_or(NO_CODE)?;
        if parts.iter().any(|part| part != first) {
            return Err(TOO_FAR);
        }
        let file = changes.files.get(first.0).ok_or(NO_CODE)?;
        let note = LineRemark::about(&file.path, &rows, "").ok_or(NO_CODE)?;
        Ok(note.within(file))
    }

    /// What this key does to the code in front of the user, for a hint.
    pub fn name_in_code(&self, cmd: Cmd, s: &Snapshot) -> Option<&'static str> {
        let wanted = forms::wanted(cmd, &self.form_place(s), s)?;
        let Wanted::Review(id, wish, Some(seen)) = wanted else {
            return None;
        };
        let pr = s.prs.iter().find(|pr| pr.id == id && pr.is_open())?;
        let is_mine = s.github_me.as_ref().is_some_and(|me| me.id == pr.author.id);
        match wish {
            Wish::Note => seen.lines.is_ok().then_some("Note"),
            Wish::Approve => Some(if is_mine { "Review" } else { "Approve" }),
            Wish::RequestChanges => (!is_mine).then_some("Request changes"),
            Wish::SendToTeam => None,
        }
    }

    pub fn end_selection(&mut self) {
        self.picked.end_selection();
    }

    fn line(&self, about: About) -> Option<&Row> {
        let About::Line { file, hunk, line } = about else {
            return None;
        };
        match &self.changes()?.files.get(file)?.body {
            ChangeBody::Rows(hunks) => hunks.get(hunk)?.lines.get(line),
            _ => None,
        }
    }

    fn about_cursor(&self, subject: &Subject) -> Option<About> {
        if self.tab != Tab::Changes {
            return None;
        }
        let doc = self.doc(subject);
        let index = self.pagers[self.tab.index()].index(&doc);
        doc.rows.get(index)?.about
    }

    fn file_at_cursor(&self, subject: &Subject) -> Option<&FileChange> {
        let (About::Listed(index) | About::File(index) | About::Line { file: index, .. }) =
            self.about_cursor(subject)?;
        self.changes()?.files.get(index)
    }

    fn is_folded(&self, path: &str) -> bool {
        let folded = self.pr.as_ref().and_then(|pr| self.picked.folded(pr));
        folded.is_some_and(|paths| paths.contains(path))
    }

    pub(super) fn changes(&self) -> Option<&Changes> {
        self.looks.changes(self.pr.as_ref()?)
    }
}

/// What to say about copied lines, of which some were `cut`.
fn copied(lines: &[&str], cut: usize) -> String {
    let what = match lines {
        [line] => words::count(line.chars().count(), "character", "characters"),
        lines => format!("{} lines", lines.len()),
    };
    let missing = match cut {
        0 => String::new(),
        1 if lines.len() == 1 => " The line was too long and is cut.".into(),
        1 => " One was too long and is cut.".into(),
        cut => format!(" {cut} were too long and are cut."),
    };
    format!("Copied {what}.{missing}")
}
