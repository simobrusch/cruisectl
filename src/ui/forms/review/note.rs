//! A note on lines of the change. It stays on this computer until the review goes out.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use jiff::Timestamp;
use ratatui::Frame;
use ratatui::layout::Rect;

use super::{NEW_COMMITS, NOT_READ, Notes, place};
use crate::domain::{Content, Deed, LineRemark, Pr, PrId, ReviewDraft, ReviewKind, Sha};
use crate::protocol::DraftRequest;
use crate::ui::app::hints::Hint;
use crate::ui::forms::fields::{EDIT, Fields, SEND, one_row};
use crate::ui::forms::start::page::{Page, hint};
use crate::ui::forms::{Form, FormStep, Opened};
use crate::ui::hits::Target;
use crate::ui::screens::View;

pub const NO_CODE: &str = "Go to a line of code in Changes first.";
const TEXT: &str = "Text";
const EMPTY: &str = "Write something first.";
const STAYS_HERE: &str = "It stays on this computer until you send your review.";
const DELETE: KeyEvent = KeyEvent::new(KeyCode::Char('x'), KeyModifiers::CONTROL);

/// `lines` has no text yet.
pub fn open(pr: &Pr, head: &Sha, lines: LineRemark) -> Opened {
    Opened::Form(Box::new(NoteForm {
        pr: pr.id.clone(),
        head: head.clone(),
        lines,
        fields: Fields::default().long(TEXT, ""),
        was: None,
        notes: Notes::Asked,
        is_old: false,
        is_saving: false,
        problem: None,
    }))
}

#[derive(Debug)]
struct NoteForm {
    pr: PrId,
    head: Sha,
    lines: LineRemark,
    fields: Fields,
    /// The text that these lines have already.
    was: Option<String>,
    notes: Notes,
    is_old: bool,
    is_saving: bool,
    problem: Option<&'static str>,
}

impl NoteForm {
    fn text(&self) -> &str {
        self.fields.text(TEXT).trim()
    }

    fn note(&self) -> LineRemark {
        LineRemark {
            body: self.text().into(),
            ..self.lines.clone()
        }
    }

    /// Shows what the lines have already, unless the user was faster.
    fn show_old(&mut self) {
        let mut lines = self
            .notes
            .draft()
            .into_iter()
            .flat_map(|draft| &draft.lines);
        let old = lines.find(|note| note.is_at(&self.lines));
        self.was = old.map(|note| note.body.clone());
        if let Some(was) = self.was.as_ref().filter(|_| self.text().is_empty()) {
            self.fields.set(TEXT, was);
        }
    }

    /// Lets the engine keep all notes, with this one instead of an older one there.
    fn keep(&mut self, note: Option<LineRemark>) -> FormStep {
        self.problem = if self.is_old {
            Some(NEW_COMMITS)
        } else if !matches!(self.notes, Notes::Here(..)) {
            Some(NOT_READ)
        } else {
            None
        };
        if self.problem.is_some() {
            return FormStep::Stay;
        }
        let known = self.notes.draft().cloned();
        let mut draft = known.unwrap_or_else(|| ReviewDraft {
            pr: self.pr.clone(),
            head: self.head.clone(),
            verdict: None,
            body: String::new(),
            lines: Vec::new(),
            lost: Vec::new(),
            at: Timestamp::now(),
        });
        draft.at = Timestamp::now();
        let old = draft.lines.iter().position(|its| its.is_at(&self.lines));
        match (old, note) {
            (Some(at), Some(note)) => draft.lines[at] = note,
            (Some(at), None) => {
                draft.lines.remove(at);
            }
            (None, note) => draft.lines.extend(note),
        }
        self.is_saving = true;
        let is_empty = draft.lines.is_empty() && draft.lost.is_empty() && draft.body.is_empty();
        FormStep::Draft(if is_empty {
            DraftRequest::Drop(self.pr.clone())
        } else {
            DraftRequest::Keep(Box::new(draft))
        })
    }

    fn save(&mut self) -> FormStep {
        if self.text().is_empty() {
            self.problem = Some(EMPTY);
            return FormStep::Stay;
        }
        self.keep(Some(self.note()))
    }

    fn hints(&self) -> Vec<Hint> {
        let save = Hint::new("Ctrl+s", "Save", Target::Key(SEND));
        let delete = Hint::new("Ctrl+x", "Delete", Target::Key(DELETE));
        let delete = Some(delete).filter(|_| self.was.is_some());
        let close = hint("Esc", "Cancel", KeyCode::Esc);
        let fields = self.fields.hints();
        [save]
            .into_iter()
            .chain(delete)
            .chain(fields)
            .chain([close])
            .collect()
    }
}

impl Form for NoteForm {
    fn draw(&self, frame: &mut Frame, area: Rect, view: &View) {
        let columns = usize::from(area.width);
        let mut lines = self.lines.code.lines();
        let code = one_row(lines.next().unwrap_or_default(), columns);
        let more = match lines.count() {
            0 => None,
            1 => Some("And 1 more line.".to_string()),
            count => Some(format!("And {count} more lines.")),
        };
        let about = [Some(code), more, Some(STAYS_HERE.into())];
        let about: Vec<_> = about.into_iter().flatten().collect();
        let page = Page {
            title: &format!("Note on {}", place(&self.lines)),
            about: &about,
            problem: self.problem.or(self.is_old.then_some(NEW_COMMITS)),
            hints: &self.hints(),
        };
        let inside = page.draw(frame, area, view);
        self.fields.draw(frame, inside, view);
    }

    fn on_key(&mut self, key: KeyEvent) -> FormStep {
        self.problem = None;
        if key.code == KeyCode::Esc {
            return FormStep::Close;
        } else if key == SEND {
            return self.save();
        } else if key == DELETE && self.was.is_some() {
            return self.keep(None);
        } else if let Some(text) = self.fields.to_edit().filter(|_| key == EDIT) {
            return FormStep::Edit(text);
        }
        self.fields.on_key(key);
        FormStep::Stay
    }

    fn on_point(&mut self, text: &str, limit: usize, column: usize) {
        self.fields.on_point(text, limit, column);
    }

    fn on_paste(&mut self, text: &str) {
        self.fields.on_paste(text);
    }

    fn on_text(&mut self, text: String) {
        self.fields.edited(text);
    }

    fn first_draft(&self) -> Option<DraftRequest> {
        Some(DraftRequest::Read(self.pr.clone()))
    }

    fn on_draft(&mut self, answer: Result<Option<&ReviewDraft>, &str>) -> FormStep {
        let is_saving = std::mem::take(&mut self.is_saving);
        let Ok(draft) = answer else {
            // The app says why, and the text is still here.
            return FormStep::Stay;
        };
        if is_saving {
            return FormStep::Done;
        }
        let (notes, next) = Notes::take(draft, &self.head);
        self.notes = notes;
        self.show_old();
        next
    }

    fn on_look(&mut self, content: &Content) {
        let was_there = self.notes.draft().is_some();
        self.is_old = !self.notes.look(content, &self.head);
        if !was_there {
            self.show_old();
        }
    }

    fn holds(&self) -> Option<Deed> {
        let is_new = self.was.as_deref().map(str::trim) != Some(self.text());
        let deed = Deed::Review {
            pr: self.pr.clone(),
            head: self.head.clone(),
            verdict: ReviewKind::Comment,
            body: String::new(),
            lines: vec![self.note()],
        };
        (is_new && !self.text().is_empty()).then_some(deed)
    }

    fn on_kept(&mut self, deed: &Deed) -> bool {
        let Deed::Review {
            pr,
            verdict: ReviewKind::Comment,
            body,
            lines,
            head,
        } = deed
        else {
            return false;
        };
        let [note] = &lines[..] else {
            return false;
        };
        let is_ours =
            (pr, head) == (&self.pr, &self.head) && body.is_empty() && note.is_at(&self.lines);
        if is_ours {
            self.fields.set(TEXT, &note.body);
        }
        is_ours
    }
}
