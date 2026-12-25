//! Reviews of a pull request: notes on its lines, which stay on this computer until they
//! all go out with one verdict, and the wish that others review it.

mod note;
mod team;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::text::Line;

use super::fields::{EDIT, Fields, SEND, one_row, short};
use super::start::page::{Page, hint};
use super::{Form, FormStep, Opened};
use crate::domain::{
    Content, Deed, LineRemark, Pr, PrId, ReviewDraft, ReviewKind, Sha, Snapshot, Subject, in_quotes,
};
use crate::protocol::DraftRequest;
use crate::ui::app::hints::Hint;
use crate::ui::hits::Target;
use crate::ui::screens::View;
use crate::ui::text::clean;

const VERDICT: &str = "Verdict";
const TEXT: &str = "Text";
const NAMES: [(ReviewKind, &str); 3] = [
    (ReviewKind::Approve, "Approve"),
    (ReviewKind::RequestChanges, "Request changes"),
    (ReviewKind::Comment, "Comment"),
];
/// So many notes leave room for the text.
const MOST_NOTES: usize = 5;
const TAKE: KeyEvent = KeyEvent::new(KeyCode::Char('t'), KeyModifiers::CONTROL);
const NO_PR: &str = "This pull request isn't in the list any more.";
pub(super) const NEW_COMMITS: &str =
    "New commits came since you looked. Close this and look at them first.";
const NOT_READ: &str = "Wait until your notes are here.";
const NOT_PLACED: &str = "Wait until the changes are here, to see where your notes belong.";
const NO_WORDS: &str = "GitHub wants a text for this. Write one first.";
const LOST: &str = "Some notes have no line any more. Put them into the text first.";
const CHANGED: &str = "Your notes have changed meanwhile. Look at them again.";
const YOUR_OWN: &str = "This is yours, so GitHub lets you only comment on it.";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wish {
    Approve,
    RequestChanges,
    /// A note on the lines under the cursor.
    Note,
    SendToTeam,
}

/// What the user has in front of them in the changes.
#[derive(Debug, Clone, PartialEq)]
pub struct Seen {
    pub head: Sha,
    /// The selected lines, still without a text, or why there can be no note there.
    pub lines: Result<LineRemark, &'static str>,
}

pub fn open(id: &PrId, wish: Wish, seen: Option<&Seen>, s: &Snapshot) -> Result<Opened, String> {
    let pr = s.prs.iter().find(|pr| pr.id == *id).ok_or(NO_PR)?;
    if !pr.is_open() {
        let state = if pr.is_merged() { "merged" } else { "closed" };
        return Err(format!("This is {state} already."));
    }
    let head = seen.map_or(&pr.head, |seen| &seen.head);
    let verdict = match wish {
        Wish::SendToTeam => return Ok(team::open(pr, head, s)),
        Wish::Note => {
            let lines = seen.map_or(Err(note::NO_CODE), |seen| seen.lines.clone())?;
            return Ok(note::open(pr, head, lines));
        }
        Wish::Approve => ReviewKind::Approve,
        Wish::RequestChanges => ReviewKind::RequestChanges,
    };
    let is_mine = s.github_me.as_ref().is_some_and(|me| me.id == pr.author.id);
    let form = ReviewForm::new(pr, head, verdict, is_mine);
    Ok(Opened::Form(Box::new(form)))
}

/// The notes as they are on this computer, for the commit that the user sees.
#[derive(Debug)]
enum Notes {
    Asked,
    /// They are about an older commit, so the changes have to tell where they belong now.
    Older(Box<ReviewDraft>),
    /// If they moved, also as the engine still has them.
    Here(Option<Box<ReviewDraft>>, Option<Box<ReviewDraft>>),
}

impl Notes {
    /// What came from the engine, and what to read next.
    fn take(draft: Option<&ReviewDraft>, head: &Sha) -> (Self, FormStep) {
        let draft = draft.cloned().map(Box::new);
        match draft {
            Some(draft) if draft.head != *head => {
                let look = FormStep::Look(Subject::Changes(draft.pr.clone()));
                (Self::Older(draft), look)
            }
            draft => (Self::Here(draft, None), FormStep::Stay),
        }
    }

    /// `false` if there are newer commits than those that the user sees.
    fn look(&mut self, content: &Content, head: &Sha) -> bool {
        let Content::Changes(changes) = content else {
            return true;
        };
        if changes.head != *head {
            return false;
        }
        if let Self::Older(draft) = self {
            let moved = draft.clone().moved_to(changes);
            *self = Self::Here(Some(Box::new(moved)), Some(draft.clone()));
        }
        true
    }

    /// What the engine has to hear before anything else if they moved.
    fn to_move(&self) -> Option<FormStep> {
        let Self::Here(Some(now), Some(was)) = self else {
            return None;
        };
        let (was, now) = (was.clone(), now.clone());
        Some(FormStep::Draft(DraftRequest::Move { was, now }))
    }

    fn draft(&self) -> Option<&ReviewDraft> {
        match self {
            Self::Here(draft, _) => draft.as_deref(),
            Self::Asked | Self::Older(_) => None,
        }
    }
}

#[derive(Debug)]
struct ReviewForm {
    pr: PrId,
    name: String,
    head: Sha,
    is_mine: bool,
    /// What GitHub lets the user say, as the options of the first field.
    kinds: Vec<ReviewKind>,
    fields: Fields,
    notes: Notes,
    /// Those without a line whose words are in the text now. The engine still has them,
    /// until the text is kept.
    in_text: Vec<LineRemark>,
    /// There are newer commits than those that the user has seen.
    is_old: bool,
    /// Whether the review goes out once the engine has the moved notes.
    is_sending: bool,
    problem: Option<&'static str>,
}

impl ReviewForm {
    fn new(pr: &Pr, head: &Sha, verdict: ReviewKind, is_mine: bool) -> Self {
        let kinds = NAMES
            .into_iter()
            .filter(|(kind, _)| !is_mine || *kind == ReviewKind::Comment);
        let kinds: Vec<_> = kinds.collect();
        let names = kinds.iter().map(|(_, name)| *name).collect();
        let place = kinds.iter().position(|(kind, _)| *kind == verdict);
        let fields = Fields::default().choice(VERDICT, names, place.unwrap_or(0));
        Self {
            pr: pr.id.clone(),
            name: in_quotes(&pr.title),
            head: head.clone(),
            is_mine,
            kinds: kinds.into_iter().map(|(kind, _)| kind).collect(),
            fields: fields.long(TEXT, "").at(TEXT),
            notes: Notes::Asked,
            in_text: Vec::new(),
            is_old: false,
            is_sending: false,
            problem: None,
        }
    }

    fn verdict(&self) -> ReviewKind {
        let chosen = self.fields.chosen(VERDICT).unwrap_or(0);
        self.kinds
            .get(chosen)
            .copied()
            .unwrap_or(ReviewKind::Comment)
    }

    fn lost(&self) -> Vec<&LineRemark> {
        let all = self.notes.draft().into_iter();
        let all = all.flat_map(|draft| &draft.lost);
        let is_new = |note: &&LineRemark| !self.in_text.iter().any(|its| its.is_same(note));
        all.filter(is_new).collect()
    }

    fn lines(&self) -> &[LineRemark] {
        self.notes.draft().map_or(&[], |draft| &draft.lines)
    }

    fn deed(&self) -> Deed {
        Deed::Review {
            pr: self.pr.clone(),
            head: self.head.clone(),
            verdict: self.verdict(),
            body: self.fields.text(TEXT).trim().into(),
            lines: self.lines().to_vec(),
        }
    }

    /// First the engine gets the notes as they go out, so that it knows afterwards which
    /// of them are on GitHub.
    fn send(&mut self) -> FormStep {
        let has_text = !self.fields.text(TEXT).trim().is_empty();
        let problem = if self.is_old {
            NEW_COMMITS
        } else if matches!(self.notes, Notes::Asked) {
            NOT_READ
        } else if matches!(self.notes, Notes::Older(_)) {
            NOT_PLACED
        } else if !self.lost().is_empty() {
            LOST
        } else if !has_text && self.verdict() != ReviewKind::Approve {
            NO_WORDS
        } else if let Some(step) = self.notes.to_move() {
            self.is_sending = true;
            return step;
        } else {
            return FormStep::Send(Box::new(self.deed().into()));
        };
        self.problem = Some(problem);
        FormStep::Stay
    }

    /// Notes that GitHub can't show at a line still say something.
    fn take_lost(&mut self) {
        let lost: Vec<LineRemark> = self.lost().into_iter().cloned().collect();
        if lost.is_empty() {
            return;
        }
        let old = self.fields.text(TEXT).trim_end().to_string();
        let said = lost.iter().map(in_words);
        let parts = Some(old)
            .filter(|old| !old.is_empty())
            .into_iter()
            .chain(said);
        let text = parts.collect::<Vec<_>>().join("\n\n");
        self.fields.set(TEXT, &text);
        self.in_text.extend(lost);
    }

    fn about(&self) -> Vec<String> {
        let commit = format!("Commit {}.", short(&self.head));
        let own = self.is_mine.then(|| YOUR_OWN.into());
        [commit].into_iter().chain(own).collect()
    }

    fn hints(&self) -> Vec<Hint> {
        let send = Hint::new("Ctrl+s", "Send", Target::Key(SEND));
        let take = Hint::new("Ctrl+t", "Notes into the text", Target::Key(TAKE));
        let take = (!self.lost().is_empty()).then_some(take);
        let close = hint("Esc", "Cancel", KeyCode::Esc);
        let fields = self.fields.hints().into_iter();
        [send]
            .into_iter()
            .chain(take)
            .chain(fields)
            .chain([close])
            .collect()
    }

    /// The rows above the fields. Those without a line come first, since they need an
    /// answer.
    fn rows(&self, columns: usize, view: &View) -> Vec<Line<'static>> {
        let (lost, lines) = (self.lost(), self.lines());
        let lines: Vec<&LineRemark> = lines.iter().collect();
        let row = |note: &LineRemark| {
            let was = note.written_at.map(|line| format!(" (was {line})"));
            let was = was.unwrap_or_default();
            let text = format!("{}{was}  {}", place(note), note.body);
            format!("  {}", one_row(&text, columns.saturating_sub(2)))
        };
        let part = |title: String, notes: &[&LineRemark], style| {
            if notes.is_empty() {
                return Vec::new();
            }
            let mut rows = vec![Line::styled(title, style)];
            rows.extend(
                notes
                    .iter()
                    .take(MOST_NOTES)
                    .map(|note| Line::raw(row(note))),
            );
            if notes.len() > MOST_NOTES {
                let more = format!("  And {} more.", notes.len() - MOST_NOTES);
                rows.push(Line::styled(more, view.theme.dim()));
            }
            rows
        };
        let title = |count, what| match count {
            1 => format!("1 note {what}"),
            count => format!("{count} notes {what}"),
        };
        let gone = title(lost.len(), "without a line in these changes:");
        let here = match lines
            .iter()
            .filter(|note| note.written_at.is_some())
            .count()
        {
            0 => title(lines.len(), "on lines:"),
            moved => title(lines.len(), &format!("on lines, {moved} moved since:")),
        };
        let mut rows = part(gone, &lost, view.theme.warning());
        rows.extend(part(here, &lines, view.theme.dim()));
        if !rows.is_empty() {
            rows.push(Line::default());
        }
        rows
    }
}

/// The notes of this commit, and those without a line.
type Parts<'a> = (&'a Sha, &'a [LineRemark], &'a [LineRemark]);

fn parts_of(draft: Option<&ReviewDraft>) -> Option<Parts<'_>> {
    draft.map(|draft| (&draft.head, &draft.lines[..], &draft.lost[..]))
}

fn in_words(note: &LineRemark) -> String {
    format!("{}: {}", place(note), note.body.trim())
}

/// Such as `src/pay.rs:3-5`.
pub(in crate::ui) fn place(note: &LineRemark) -> String {
    let path = clean(&note.path);
    match note.from {
        Some(from) => format!("{path}:{from}-{}", note.line),
        None => format!("{path}:{}", note.line),
    }
}

impl Form for ReviewForm {
    fn draw(&self, frame: &mut Frame, area: Rect, view: &View) {
        let page = Page {
            title: &format!("Review {} {}", self.pr, self.name),
            about: &self.about(),
            problem: self.problem.or(self.is_old.then_some(NEW_COMMITS)),
            hints: &self.hints(),
        };
        let inside = page.draw(frame, area, view);
        let rows = self.rows(usize::from(inside.width), view);
        let height = u16::try_from(rows.len()).unwrap_or(u16::MAX);
        let parts = [Constraint::Length(height), Constraint::Fill(1)];
        let [notes, fields] = Layout::vertical(parts).areas(inside);
        for (line, row) in rows.into_iter().zip(notes.rows()) {
            frame.render_widget(line, row);
        }
        self.fields.draw(frame, fields, view);
    }

    fn on_key(&mut self, key: KeyEvent) -> FormStep {
        self.problem = None;
        if key.code == KeyCode::Esc {
            return FormStep::Close;
        } else if key == SEND {
            return self.send();
        } else if key == TAKE {
            self.take_lost();
        } else if let Some(text) = self.fields.to_edit().filter(|_| key == EDIT) {
            return FormStep::Edit(text);
        } else {
            self.fields.on_key(key);
        }
        FormStep::Stay
    }

    fn on_choice(&mut self, id: &str, _: bool) -> FormStep {
        self.fields.on_choice(id);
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
        let is_sending = std::mem::take(&mut self.is_sending);
        match answer {
            Ok(draft) => {
                let (notes, next) = Notes::take(draft, &self.head);
                let old = std::mem::replace(&mut self.notes, notes);
                if !is_sending {
                    return next;
                }
                // Only what the user has seen goes out.
                if parts_of(old.draft()) == parts_of(draft) {
                    return self.send();
                }
                self.problem = Some(CHANGED);
                next
            }
            // The app says why. Notes that are only kept in memory still count.
            Err(_) => FormStep::Stay,
        }
    }

    fn on_look(&mut self, content: &Content) {
        self.is_old = !self.notes.look(content, &self.head);
    }

    /// The notes stay anyway, so only the text could be lost.
    fn holds(&self) -> Option<Deed> {
        let has_text = !self.fields.text(TEXT).trim().is_empty();
        has_text.then(|| self.deed())
    }

    fn notes_in_text(&self) -> &[LineRemark] {
        &self.in_text
    }

    fn on_kept(&mut self, deed: &Deed) -> bool {
        let Deed::Review {
            pr,
            head,
            verdict,
            body,
            lines,
        } = deed
        else {
            return false;
        };
        // Its line may not be there any more, so nothing else would show it again.
        if let [note] = &lines[..]
            && *verdict == ReviewKind::Comment
            && body.is_empty()
            && (pr, true) == (&self.pr, *head != self.head)
        {
            self.fields.set(TEXT, &in_words(note));
            return true;
        }
        // One without a text and a verdict is a single note, which has its own form.
        let is_whole = *verdict == ReviewKind::Approve || !body.is_empty();
        let is_ours = *pr == self.pr && *verdict == self.verdict() && is_whole;
        if is_ours {
            self.fields.set(TEXT, body);
        }
        is_ours
    }
}
