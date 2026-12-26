//! Answers to what others wrote about a pull request.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use jiff::Timestamp;
use ratatui::Frame;
use ratatui::layout::{Position, Rect};
use ratatui::text::Line;

use super::start::page::{Page, hint};
use super::{Form, FormStep, Opened};
use crate::domain::{
    Answered, Deed, FilePlace, PrId, Remark, RemarkId, RemarkKind, SeenRemark, ThreadId,
    ThreadKind, ThreadRights,
};
use crate::ui::app::hints::Hint;
use crate::ui::hits::Target;
use crate::ui::screens::View;
use crate::ui::screens::looks::place;
use crate::ui::screens::post::Area;
use crate::ui::text::{clean, fit};

/// GitHub refuses longer ones.
const MOST: usize = 65_536;

/// With a review that was begun there. The app reads the talk again after that, since
/// the user can have sent it by now.
pub const BEGUN: &str =
    "You began a review on GitHub. Send or delete it there first. Press {browser}.";
const NO_COMMENT: &str = "Go to a comment first.";
const NO_REPLY: &str = "GitHub doesn't let you answer here.";
const NO_REOPEN: &str = "GitHub doesn't let you open this again.";
const NO_RESOLVE: &str = "GitHub doesn't let you resolve this. Reject it with {stop} and say why.";
const NOT_SEEN: &str = "An AI wrote this. Reject it with {stop} and say why, or it stays open.";
const REJECTED: &str = "You rejected this. Change that with {stop}.";
const NOBODY_WAITS: &str = "Nobody waits for an answer here.";
const OF_PERSON: &str = "A person wrote this. Answer it with {comment}.";
const RESOLVED: &str = "This is resolved already.";

const EMPTY: &str = "Write something first.";
const NO_REASON: &str = "Say why first.";
const TOO_LONG: &str = "GitHub takes at most 65,536 characters. Make it shorter.";
const NO_THREADS: &str = "GitHub has no conversation for this. Your text goes below the pull \
    request.";
const STAYS_HERE: &str = "The reason stays on this computer. On GitHub, nothing changes.";

/// What to do with the remark under the cursor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wish {
    Reply,
    /// It is settled.
    Agree,
    /// It is wrong, with a reason.
    Reject,
}

/// A remark as the user saw it, with what GitHub lets them do there.
#[derive(Debug, Clone, PartialEq)]
pub struct Said {
    pub thread: ThreadId,
    pub kind: ThreadKind,
    pub place: Option<FilePlace>,
    pub is_resolved: bool,
    pub can: ThreadRights,
    /// All that the user could read in the thread.
    pub seen: Vec<SeenRemark>,
    pub remark: Remark,
    pub is_mine: bool,
    pub has_pending_review: bool,
}

/// What a wish means for this remark.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Reply,
    /// Below the pull request.
    Comment,
    Resolve,
    Reopen,
    /// Only here, and only for the user.
    See,
    Forget,
    Reject,
}

impl Step {
    /// For a hint.
    pub fn name(self) -> &'static str {
        match self {
            Self::Reply => "Answer",
            Self::Comment => "Comment",
            Self::Resolve => "Resolve",
            Self::Reopen => "Reopen",
            Self::See => "Seen",
            Self::Forget => "Take back",
            Self::Reject => "Reject",
        }
    }
}

/// The error is what to tell the user. It names a key by its action.
pub fn step(wish: Wish, said: Option<&Said>) -> Result<Step, &'static str> {
    match (wish, said) {
        (Wish::Reply, None) => Ok(Step::Comment),
        (_, None) => Err(NO_COMMENT),
        (Wish::Reply, Some(said)) => reply(said),
        (Wish::Agree, Some(said)) => agree(said),
        (Wish::Reject, Some(said)) => reject(said),
    }
}

fn reply(said: &Said) -> Result<Step, &'static str> {
    match said.kind {
        ThreadKind::Conversation | ThreadKind::Review => Ok(Step::Comment),
        ThreadKind::Lines if !said.can.reply => Err(NO_REPLY),
        ThreadKind::Lines => Ok(Step::Reply),
    }
}

fn agree(said: &Said) -> Result<Step, &'static str> {
    let remark = &said.remark;
    if said.kind == ThreadKind::Lines {
        if said.is_resolved {
            return if said.can.reopen {
                Ok(Step::Reopen)
            } else {
                Err(NO_REOPEN)
            };
        }
        if said.can.resolve {
            return Ok(Step::Resolve);
        }
    }
    match &remark.answer {
        Some(Answered::Seen) => return Ok(Step::Forget),
        Some(Answered::Rejected(_)) => return Err(REJECTED),
        _ => {}
    }
    if !remark.open || said.is_mine && !remark.from_ai {
        return Err(NOBODY_WAITS);
    }
    match remark.kind {
        _ if !remark.from_ai => Ok(Step::See),
        // Of an AI, only this has nothing to fix in it.
        RemarkKind::Summary => Ok(Step::See),
        RemarkKind::Thread if said.kind == ThreadKind::Lines => Err(NO_RESOLVE),
        RemarkKind::Thread | RemarkKind::ChangesRequested => Err(NOT_SEEN),
    }
}

fn reject(said: &Said) -> Result<Step, &'static str> {
    if !said.remark.from_ai {
        Err(OF_PERSON)
    } else if said.remark.answer == Some(Answered::Resolved) {
        Err(RESOLVED)
    } else {
        Ok(Step::Reject)
    }
}

/// For the Review tab.
pub fn open(pr: &PrId, wish: Wish, said: Option<&Said>) -> Result<Opened, String> {
    let step = step(wish, said)?;
    let deed = |deed: Deed| Ok(Opened::Deed(Box::new(deed.into())));
    let form = |form: TextForm| Ok(Opened::Form(Box::new(form)));
    let Some(said) = said else {
        return form(TextForm::comment(pr, None));
    };
    let resolve = |resolved| Deed::Resolve {
        pr: pr.clone(),
        thread: said.thread.clone(),
        resolved,
        seen: said.seen.clone(),
    };
    let remark = || said.remark.id.clone();
    match step {
        Step::Comment => form(TextForm::comment(pr, Some(said))),
        Step::Reply if said.has_pending_review => Err(BEGUN.into()),
        Step::Reply => form(TextForm::reply(pr, said)),
        Step::Reject => form(TextForm::reject(pr, said)),
        Step::Resolve => deed(resolve(true)),
        Step::Reopen => deed(resolve(false)),
        Step::See => deed(Deed::Answer {
            pr: pr.clone(),
            remark: remark(),
            answer: Answered::Seen,
            edited: said.remark.edited,
        }),
        Step::Forget => deed(Deed::ForgetAnswer {
            pr: pr.clone(),
            remark: remark(),
        }),
    }
}

/// Where the text goes.
#[derive(Debug)]
enum To {
    PullRequest,
    Thread(ThreadId),
    /// Nowhere. It is the reason against this one.
    Remark {
        id: RemarkId,
        /// When the text was changed that the reason is about.
        edited: Option<Timestamp>,
    },
}

#[derive(Debug)]
struct TextForm {
    pr: PrId,
    to: To,
    title: String,
    /// What was said, and where the text goes.
    about: Vec<String>,
    text: Area,
    /// The reason that counts so far.
    was: Option<String>,
    problem: Option<&'static str>,
}

impl TextForm {
    fn new(pr: &PrId, to: To, title: String, said: Option<&Said>, note: Option<&str>) -> Self {
        let quote = said.map(|said| {
            let text = &said.remark.text;
            // Code in one row says nothing.
            let prose = text
                .split("```")
                .next()
                .filter(|prose| !prose.trim().is_empty());
            let words = prose.unwrap_or(text).split_whitespace();
            let words = words.collect::<Vec<_>>().join(" ");
            format!("{}: {}", author(said), clean(&words))
        });
        Self {
            pr: pr.clone(),
            to,
            title,
            about: quote.into_iter().chain(note.map(Into::into)).collect(),
            text: Area::new(String::new()),
            was: None,
            problem: None,
        }
    }

    fn comment(pr: &PrId, said: Option<&Said>) -> Self {
        let title = format!("Comment on #{}", pr.number);
        Self::new(pr, To::PullRequest, title, said, said.map(|_| NO_THREADS))
    }

    fn reply(pr: &PrId, said: &Said) -> Self {
        let title = format!("Answer {}{}", author(said), where_it_is(said));
        let to = To::Thread(said.thread.clone());
        Self::new(pr, to, title, Some(said), None)
    }

    fn reject(pr: &PrId, said: &Said) -> Self {
        let title = format!("Reject what {} said{}", author(said), where_it_is(said));
        let to = To::Remark {
            id: said.remark.id.clone(),
            edited: said.remark.edited,
        };
        let was = match &said.remark.answer {
            Some(Answered::Rejected(why)) => Some(why.clone()),
            _ => None,
        };
        Self {
            text: Area::new(was.clone().unwrap_or_default()),
            was,
            ..Self::new(pr, to, title, Some(said), Some(STAYS_HERE))
        }
    }

    fn deed(&self) -> Deed {
        let (pr, body) = (self.pr.clone(), self.text.text().to_string());
        match &self.to {
            To::PullRequest => Deed::Comment { pr, body },
            To::Thread(thread) => Deed::Reply {
                pr,
                thread: thread.clone(),
                body,
            },
            To::Remark { id, edited } => Deed::Answer {
                pr,
                remark: id.clone(),
                answer: Answered::Rejected(body.trim().into()),
                edited: *edited,
            },
        }
    }

    fn send(&mut self) -> FormStep {
        let is_reason = matches!(self.to, To::Remark { .. });
        let text = self.text.text();
        self.problem = match text.trim().is_empty() {
            true if is_reason => Some(NO_REASON),
            true => Some(EMPTY),
            false if text.chars().count() > MOST => Some(TOO_LONG),
            false => return FormStep::Send(Box::new(self.deed().into())),
        };
        FormStep::Stay
    }

    fn take_back(&self) -> FormStep {
        match &self.to {
            To::Remark { id, .. } if self.was.is_some() => {
                let deed = Deed::ForgetAnswer {
                    pr: self.pr.clone(),
                    remark: id.clone(),
                };
                FormStep::Send(Box::new(deed.into()))
            }
            _ => FormStep::Stay,
        }
    }

    fn hints(&self) -> Vec<Hint> {
        let ctrl = |keys: &str, what, c| {
            let event = KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL);
            Hint::new(keys, what, Target::Key(event))
        };
        let send = match self.to {
            To::Remark { .. } => "Reject",
            To::PullRequest | To::Thread(_) => "Send",
        };
        let back = self.was.is_some();
        [
            Some(ctrl("Ctrl+s", send, 's')),
            Some(ctrl("Ctrl+e", "Editor", 'e')),
            back.then(|| ctrl("Ctrl+x", "Take it back", 'x')),
            Some(hint("Esc", "Cancel", KeyCode::Esc)),
        ]
        .into_iter()
        .flatten()
        .collect()
    }
}

fn author(said: &Said) -> String {
    let ai = if said.remark.from_ai { " (AI)" } else { "" };
    format!("{}{ai}", clean(&said.remark.author.name))
}

fn where_it_is(said: &Said) -> String {
    let of = said.place.as_ref().map(place);
    of.map_or(String::new(), |of| format!(" in {of}"))
}

/// Draws a text that the user writes, with the cursor. `empty` stands there before the first
/// letter. The text of each target is the number of its row.
pub(super) fn draw_text(
    frame: &mut Frame,
    area: Rect,
    text: &Area,
    empty: &'static str,
    view: &View,
) {
    // The cursor behind the last letter needs a column too.
    let columns = usize::from(area.width).saturating_sub(1);
    let visible = text.view(columns, usize::from(area.height));
    let rows = text.rows();
    let row_at = |row: usize| Target::Input {
        text: row.to_string(),
        limit: columns,
    };
    view.hits.add(area, row_at(rows.len() - 1));
    if text.text().is_empty() {
        let line = Line::styled(fit(empty, columns), view.theme.dim());
        frame.render_widget(line, area);
    }
    for (at, line) in visible.clone().zip(area.rows()) {
        frame.render_widget(Line::raw(text.shown(&rows[at])), line);
        view.hits.add(line, row_at(at));
    }
    let place = text.place();
    let to_u16 = |number: usize| u16::try_from(number).unwrap_or(0);
    let y = area.y + to_u16(place.row.saturating_sub(visible.start));
    let x = (area.x + to_u16(place.column)).min(area.right().saturating_sub(1));
    frame.set_cursor_position(Position::new(x, y));
}

impl Form for TextForm {
    fn draw(&self, frame: &mut Frame, area: Rect, view: &View) {
        let page = Page {
            title: &self.title,
            about: &self.about,
            problem: self.problem,
            hints: &self.hints(),
        };
        let area = page.draw(frame, area, view);
        let empty = match self.to {
            To::Remark { .. } => "Say why it is wrong.",
            To::PullRequest | To::Thread(_) => "Markdown.",
        };
        draw_text(frame, area, &self.text, empty, view);
    }

    fn on_key(&mut self, key: KeyEvent) -> FormStep {
        if key.modifiers == KeyModifiers::CONTROL {
            match key.code {
                KeyCode::Char('s') => return self.send(),
                KeyCode::Char('e') => return FormStep::Edit(self.text.text().into()),
                KeyCode::Char('x') => return self.take_back(),
                _ => {}
            }
        }
        if key.code == KeyCode::Esc {
            return FormStep::Close;
        }
        let before = self.text.text().len();
        self.text.on_key(key);
        if self.text.text().len() != before {
            self.problem = None;
        }
        FormStep::Stay
    }

    fn on_point(&mut self, text: &str, _: usize, column: usize) {
        if let Ok(row) = text.parse() {
            self.text.point(row, column);
        }
    }

    fn on_paste(&mut self, text: &str) {
        self.text.insert(text);
        self.problem = None;
    }

    fn on_text(&mut self, text: String) {
        self.text = Area::new(text);
        self.problem = None;
    }

    fn holds(&self) -> Option<Deed> {
        let is_new = self.was.as_deref() != Some(self.text.text());
        Some(self.deed()).filter(|deed| is_new && deed.has_text())
    }

    fn on_kept(&mut self, deed: &Deed) -> bool {
        let text = match (deed, &self.to) {
            (Deed::Comment { pr, body }, To::PullRequest) if *pr == self.pr => body,
            (Deed::Reply { pr, thread, body }, To::Thread(its))
                if (pr, thread) == (&self.pr, its) =>
            {
                body
            }
            (
                Deed::Answer {
                    pr,
                    remark,
                    answer: Answered::Rejected(why),
                    ..
                },
                To::Remark { id, .. },
            ) if (pr, remark) == (&self.pr, id) => why,
            _ => return false,
        };
        self.text = Area::new(text.clone());
        true
    }
}
