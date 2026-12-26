//! Where the user settles what a work can't go on without: a check that an agent has
//! weakened, or a finding about which two agents disagree. It shows one after the other.

mod words;

use std::cell::Cell;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use jiff::Timestamp;
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::text::Line;

use self::words::{Agents, Text, last_words, of_change, of_point};
use super::start::page::{Page, hint};
use super::text::draw_text;
use super::{Form, FormStep};
use crate::domain::review::LONGEST_WORDS;
use crate::domain::weakened::WeakChange;
use crate::domain::work::{
    AskedPoint, Dispute, Hold, Need, Open, ToSettle, Unsettled, UserWish, WeakId, WorkId, WorkPage,
    WorkRequest, WorkView,
};
use crate::domain::{Content, Subject};
use crate::ui::app::hints::Hint;
use crate::ui::hits::Target;
use crate::ui::screens::View;
use crate::ui::screens::post::Area;
use crate::ui::text::clean;

/// For the reason, with a row above it that says who reads it, and an empty one.
const ROWS_OF_REASON: u16 = 4;
/// For the title, the problem, the keys and an empty one.
const FIXED_ROWS: u16 = 4;
const PUBLIC: &str = "Others can read your reason in the pull request.";

const NOT_HERE: &str = "Wait until all of it is here.";
const NOT_READ: &str = "Read it to the end first.";
const EMPTY: &str = "Write why this is fine.";
const TOO_LONG: &str = "A reason has at most 2,000 characters. Make it shorter.";
const HAS_REASON: &str = "Your reason is for this one. Send it or delete it first.";
const LOST: &str = "Nobody knows any more what it was. Restart cruisectl, so that it looks again.";
const NO_WORDS: &str = "No agent can fix what nobody can read. Leave it for a reason.";
const OTHER: &str = "The question is another one now.";
const SETTLED: &str = "This isn't asked any more, so there is nothing left to answer.";
const SETTLED_WITH_REASON: &str =
    "This isn't asked any more. Ctrl+e opens your reason in an editor, to copy it.";

const SURE_UNDO: &str = "Have it undone? The agent starts with that.";
const SURE_UNDO_ALL: &str = "Have all of them undone? The agent starts with that.";
const SURE_FIX: &str = "Have it fixed? The agent starts once all points are decided.";

#[derive(Debug, Clone, PartialEq, Eq)]
enum Point {
    Check(WeakId),
    Dispute(Open),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    Read,
    /// The user writes why it can stay as it is.
    Reason,
    /// The user has to say yes before an agent starts.
    Sure,
    /// Nobody asks this any more.
    Over,
}

/// What is known about the point in front of the user.
enum Known<'a> {
    NotYet,
    Lost,
    Change(&'a WeakChange),
    Dispute(&'a AskedPoint, &'a Dispute),
}

#[derive(Debug)]
struct SettleForm {
    work: WorkId,
    /// Its name, which is safe to show.
    story: String,
    criteria: Vec<String>,
    /// The program that wrote the code, and what it said last.
    writer: Option<String>,
    said: String,
    /// Since when the work asks this. The engine refuses an answer to another question.
    seen: Timestamp,
    /// All that the question names. Never empty.
    points: Vec<Point>,
    current: usize,
    stage: Stage,
    asked: Option<ToSettle>,
    folder: Option<String>,
    /// What there is to read about the current point.
    texts: Vec<Text>,
    /// The first visible row of it, and the last one that can be the first.
    top: Cell<usize>,
    last_top: Cell<usize>,
    /// How many rows of it are visible.
    room: Cell<usize>,
    /// Whether its end was on the screen.
    is_read: Cell<bool>,
    /// Whether [`Stage::Sure`] was on the screen. A key before that was no answer to it.
    is_asked: Cell<bool>,
    reason: Area,
    problem: Option<&'static str>,
    /// An answer is on its way, so the work changes because of that.
    is_sent: bool,
}

/// `story` is its name, and it is safe to show. `criteria` are those of the story. `None` if
/// the work asks nothing like this.
pub fn open(work: &WorkView, story: &str, criteria: &[String]) -> Option<Box<dyn Form>> {
    let points = points(work);
    if points.is_empty() {
        return None;
    }
    let mut form = SettleForm {
        work: work.id,
        story: story.into(),
        criteria: criteria.into(),
        writer: None,
        said: String::new(),
        seen: work.since,
        points,
        current: 0,
        stage: Stage::Read,
        asked: None,
        folder: None,
        texts: Vec::new(),
        top: Cell::default(),
        last_top: Cell::default(),
        room: Cell::new(1),
        is_read: Cell::default(),
        is_asked: Cell::default(),
        reason: Area::new(String::new()),
        problem: None,
        is_sent: false,
    };
    form.take(work);
    Some(Box::new(form))
}

/// What the work asks the user to settle. Empty if it is anything else.
fn points(work: &WorkView) -> Vec<Point> {
    if !work.asks_to_settle() {
        return Vec::new();
    }
    match &work.hold {
        Some(Hold::Weakened(checks)) => checks.iter().cloned().map(Point::Check).collect(),
        Some(Hold::Needs(Need::Disputed(open))) => {
            open.iter().cloned().map(Point::Dispute).collect()
        }
        _ => Vec::new(),
    }
}

impl SettleForm {
    fn take(&mut self, work: &WorkView) {
        self.seen = work.since;
        self.writer.clone_from(&work.agent);
        let said = work.last_run.as_ref().map(|run| run.words.clone());
        self.said = said.unwrap_or_default();
    }

    fn point(&self) -> &Point {
        &self.points[self.current]
    }

    fn known(&self) -> Known<'_> {
        // Another question can be about the same point after something new was said.
        let asked = self.asked.as_ref().filter(|asked| asked.since == self.seen);
        let Some(asked) = asked else {
            return Known::NotYet;
        };
        match (&asked.what, self.point()) {
            (Unsettled::Weakened(all), Point::Check(id)) => {
                match all.iter().find(|one| one.id == *id) {
                    Some(one) => one.change.as_ref().map_or(Known::Lost, Known::Change),
                    None => Known::NotYet,
                }
            }
            (Unsettled::Disputed(dispute), Point::Dispute(point)) => {
                let mut all = dispute.points.iter();
                let one = all.find(|one| one.point == *point);
                one.map_or(Known::NotYet, |one| Known::Dispute(one, dispute))
            }
            _ => Known::NotYet,
        }
    }

    /// Whether one of the changes is one that nobody knows. All of them are undone at once.
    fn has_lost(&self) -> bool {
        let asked = self.asked.as_ref().map(|asked| &asked.what);
        matches!(asked, Some(Unsettled::Weakened(all)) if all.iter().any(|one| one.change.is_none()))
    }

    fn all_texts(&self) -> Vec<Text> {
        match self.known() {
            Known::NotYet => Vec::new(),
            Known::Lost => vec![Text::Ours(LOST.into())],
            Known::Change(change) => {
                let writer = self.writer.as_deref().map_or("The agent".into(), clean);
                let mut texts = of_change(change, self.folder.as_deref());
                texts.extend(last_words(&writer, &self.said));
                texts
            }
            Known::Dispute(point, dispute) => {
                let agents = Agents {
                    writer: self.writer.clone(),
                    reviewer: dispute.by.clone(),
                };
                of_point(point, dispute, &agents, &self.criteria)
            }
        }
    }

    /// Something else to read has to be read anew, and before that nobody can say yes to it.
    fn refresh(&mut self) {
        let texts = self.all_texts();
        if texts == self.texts {
            return;
        }
        self.texts = texts;
        self.start_anew();
    }

    fn start_anew(&mut self) {
        self.top.set(0);
        self.is_read.set(false);
        if self.stage != Stage::Over {
            self.stage = Stage::Read;
        }
    }

    fn has_reason(&self) -> bool {
        !self.reason.text().trim().is_empty()
    }

    /// The work asks something else by now, or nothing.
    fn renew(&mut self, work: Option<&WorkView>) {
        let points = work.map(points).unwrap_or_default();
        let same = points.iter().position(|point| point == self.point());
        let work = work.filter(|_| same.is_some() || !points.is_empty() && !self.has_reason());
        let Some(work) = work else {
            // A reason must never go to something that it wasn't written for.
            self.stage = Stage::Over;
            self.texts = Vec::new();
            self.problem = Some(if self.has_reason() {
                SETTLED_WITH_REASON
            } else {
                SETTLED
            });
            return;
        };
        self.points = points;
        self.current = same.unwrap_or(0);
        self.stage = Stage::Read;
        self.take(work);
        self.texts = self.all_texts();
        self.start_anew();
        self.problem = Some(OTHER);
    }

    fn move_to(&mut self, next: Option<usize>) {
        let Some(next) = next.filter(|next| *next < self.points.len()) else {
            return;
        };
        if self.has_reason() {
            self.problem = Some(HAS_REASON);
            return;
        }
        self.current = next;
        self.texts = self.all_texts();
        self.start_anew();
    }

    fn begin_reason(&mut self) {
        self.problem = match self.known() {
            Known::NotYet => Some(NOT_HERE),
            Known::Lost => Some(LOST),
            _ if !self.is_read.get() => Some(NOT_READ),
            _ => {
                self.stage = Stage::Reason;
                None
            }
        };
    }

    fn ask_if_sure(&mut self) {
        self.problem = match self.known() {
            Known::NotYet => Some(NOT_HERE),
            Known::Lost | Known::Change(_) if self.has_lost() => Some(LOST),
            Known::Dispute(point, _)
                if point.finding.is_none() && matches!(point.point, Open::Finding(_)) =>
            {
                Some(NO_WORDS)
            }
            _ => {
                self.stage = Stage::Sure;
                self.is_asked.set(false);
                None
            }
        };
    }

    /// What stands above the keys.
    fn notice(&self) -> Option<&'static str> {
        if self.stage != Stage::Sure {
            return self.problem;
        }
        Some(match self.point() {
            Point::Check(_) if self.points.len() > 1 => SURE_UNDO_ALL,
            Point::Check(_) => SURE_UNDO,
            Point::Dispute(_) => SURE_FIX,
        })
    }

    fn tell(&mut self, what: UserWish) -> FormStep {
        self.is_sent = true;
        FormStep::Tell(Box::new(WorkRequest::Tell {
            work: self.work,
            seen: self.seen,
            what,
        }))
    }

    fn send_back(&mut self) -> FormStep {
        self.stage = Stage::Read;
        self.problem = None;
        self.tell(match self.point() {
            Point::Check(_) => UserWish::Undo,
            Point::Dispute(point) => UserWish::Decide {
                point: point.clone(),
                leave: None,
            },
        })
    }

    fn send_reason(&mut self) -> FormStep {
        let reason = self.reason.text().trim().to_owned();
        self.problem = if !clean(&reason).contains(char::is_alphanumeric) {
            Some(EMPTY)
        } else if reason.chars().count() > LONGEST_WORDS {
            Some(TOO_LONG)
        } else {
            return self.tell(match self.point() {
                Point::Check(id) => UserWish::Accept {
                    checks: vec![id.clone()],
                    reason,
                },
                Point::Dispute(point) => UserWish::Decide {
                    point: point.clone(),
                    leave: Some(reason),
                },
            });
        };
        FormStep::Stay
    }

    fn title(&self) -> String {
        let what = match self.point() {
            Point::Check(_) => "Weakened check",
            Point::Dispute(_) => "Disagreement of the agents",
        };
        let place = match self.points.len() {
            1 => String::new(),
            all => format!(" {} of {all}", self.current + 1),
        };
        format!("{what}{place} in {}", self.story)
    }

    fn hints(&self) -> Vec<Hint> {
        let ctrl = |keys: &str, what, c| {
            let event = KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL);
            Hint::new(keys, what, Target::Key(event))
        };
        let letter = |keys: &str, what, c| hint(keys, what, KeyCode::Char(c));
        let top = self.top.get();
        let below = (top < self.last_top.get()).then(|| hint("PgDn", "Read on", KeyCode::PageDown));
        let above = (top > 0).then(|| hint("PgUp", "Up", KeyCode::PageUp));
        let (accept, refuse) = match self.point() {
            Point::Check(_) => ("Accept", "Undo"),
            Point::Dispute(_) => ("Leave it", "Have it fixed"),
        };
        let hints = match self.stage {
            Stage::Read => vec![
                Some(letter("a", accept, 'a')),
                Some(letter("x", refuse, 'x')),
                below,
                above,
                (self.current > 0).then(|| hint("←", "Before", KeyCode::Left)),
                (self.current + 1 < self.points.len()).then(|| hint("→", "Next", KeyCode::Right)),
                Some(hint("Esc", "Close", KeyCode::Esc)),
            ],
            Stage::Reason => vec![
                Some(ctrl("Ctrl+s", "Send", 's')),
                below,
                above,
                Some(ctrl("Ctrl+e", "Editor", 'e')),
                Some(hint("Esc", "Back", KeyCode::Esc)),
            ],
            Stage::Sure => vec![Some(letter("y", "Yes", 'y')), Some(letter("n", "No", 'n'))],
            Stage::Over => vec![
                self.has_reason().then(|| ctrl("Ctrl+e", "Editor", 'e')),
                Some(hint("Esc", "Close", KeyCode::Esc)),
            ],
        };
        hints.into_iter().flatten().collect()
    }

    /// The visible rows of what there is to read.
    fn visible(&self, area: Rect) -> Vec<String> {
        let columns = usize::from(area.width);
        let rows = self.texts.iter().flat_map(|text| text.rows(columns));
        let rows: Vec<String> = rows.collect();
        let room = usize::from(area.height);
        self.room.set(room.max(1));
        self.last_top.set(rows.len().saturating_sub(room.max(1)));
        self.top.set(self.top.get().min(self.last_top.get()));
        let is_at_end = room > 0 && self.top.get() == self.last_top.get();
        if is_at_end && !rows.is_empty() {
            self.is_read.set(true);
        }
        rows.into_iter().skip(self.top.get()).take(room).collect()
    }

    fn scroll(&self, code: KeyCode) {
        // A row stays, so that nobody loses the place.
        let page = self.room.get().saturating_sub(1).max(1);
        let top = self.top.get();
        let top = match code {
            KeyCode::PageDown => top + page,
            KeyCode::PageUp => top.saturating_sub(page),
            KeyCode::Down => top + 1,
            KeyCode::Up => top.saturating_sub(1),
            _ => top,
        };
        self.top.set(top.min(self.last_top.get()));
    }

    fn on_read_key(&mut self, code: KeyCode) -> FormStep {
        match code {
            KeyCode::Char('a') => self.begin_reason(),
            KeyCode::Char('x') => self.ask_if_sure(),
            KeyCode::Right => self.move_to(Some(self.current + 1)),
            KeyCode::Left => self.move_to(self.current.checked_sub(1)),
            KeyCode::Char('j') => self.scroll(KeyCode::Down),
            KeyCode::Char('k') => self.scroll(KeyCode::Up),
            KeyCode::Esc => return FormStep::Close,
            code => self.scroll(code),
        }
        FormStep::Stay
    }

    fn on_reason_key(&mut self, key: KeyEvent) -> FormStep {
        match key.code {
            KeyCode::Char('s') if key.modifiers == KeyModifiers::CONTROL => {
                return self.send_reason();
            }
            KeyCode::Esc => self.stage = Stage::Read,
            KeyCode::PageDown | KeyCode::PageUp => self.scroll(key.code),
            _ => {
                self.reason.on_key(key);
            }
        }
        FormStep::Stay
    }
}

impl Form for SettleForm {
    fn draw(&self, frame: &mut Frame, area: Rect, view: &View) {
        let for_reason = match self.stage {
            Stage::Reason => ROWS_OF_REASON + 2,
            _ => 0,
        };
        // The hints name what can be scrolled, so the rows have to be known before.
        let visible = self.visible(Rect {
            height: area.height.saturating_sub(FIXED_ROWS + for_reason),
            ..area
        });
        let page = Page {
            title: &self.title(),
            about: &[],
            problem: self.notice(),
            hints: &self.hints(),
        };
        let inside = page.draw(frame, area, view);
        self.is_asked.set(self.stage == Stage::Sure);
        let rows = [Constraint::Fill(1), Constraint::Length(for_reason)];
        let [text, below] = Layout::vertical(rows).areas(inside);
        for (row, line) in visible.into_iter().zip(text.rows()) {
            frame.render_widget(Line::raw(row), line);
        }
        if self.stage == Stage::Reason {
            let rows = [
                Constraint::Length(1),
                Constraint::Length(1),
                Constraint::Fill(1),
            ];
            let [_, public, reason] = Layout::vertical(rows).areas(below);
            frame.render_widget(Line::styled(PUBLIC, view.theme.warning()), public);
            draw_text(frame, reason, &self.reason, "Say why this is fine.", view);
        }
    }

    fn on_key(&mut self, key: KeyEvent) -> FormStep {
        // The app lets no key through while an answer is on its way.
        self.is_sent = false;
        let is_editor = key.modifiers == KeyModifiers::CONTROL && key.code == KeyCode::Char('e');
        self.problem = self.problem.filter(|_| self.stage == Stage::Over);
        match self.stage {
            Stage::Reason | Stage::Over if is_editor => FormStep::Edit(self.reason.text().into()),
            Stage::Reason => self.on_reason_key(key),
            Stage::Over if key.code == KeyCode::Esc => FormStep::Close,
            _ if !key.modifiers.is_empty() => FormStep::Stay,
            Stage::Read => self.on_read_key(key.code),
            Stage::Sure if !self.is_asked.get() => FormStep::Stay,
            Stage::Sure if key.code == KeyCode::Char('y') => self.send_back(),
            Stage::Sure => {
                self.stage = Stage::Read;
                FormStep::Stay
            }
            Stage::Over => FormStep::Stay,
        }
    }

    fn on_point(&mut self, text: &str, _: usize, column: usize) {
        if let Ok(row) = text.parse() {
            self.reason.point(row, column);
        }
    }

    fn on_paste(&mut self, text: &str) {
        if self.stage == Stage::Reason {
            self.reason.insert(text);
            self.problem = None;
        }
    }

    fn on_text(&mut self, text: String) {
        self.reason = Area::new(text);
    }

    fn first_look(&self) -> Option<Subject> {
        Some(Subject::Work(self.work))
    }

    fn on_look(&mut self, content: &Content) {
        if let Content::Work(page) = content {
            let WorkPage {
                to_settle, folder, ..
            } = &**page;
            self.asked.clone_from(to_settle);
            self.folder.clone_from(folder);
            if self.stage != Stage::Over {
                self.refresh();
            }
        }
    }

    fn has_unkept_text(&self) -> bool {
        self.has_reason()
    }

    fn on_refusal(&mut self) {
        self.is_sent = false;
    }

    fn on_works(&mut self, works: &[WorkView]) -> bool {
        if self.is_sent {
            return false;
        }
        let work = works.iter().find(|work| work.id == self.work);
        let now = work.map(points).unwrap_or_default();
        let was_over = self.stage == Stage::Over;
        let is_as_seen = work.is_some_and(|work| work.since == self.seen) && now == self.points;
        if is_as_seen && !was_over || was_over && !now.contains(self.point()) {
            return false;
        }
        self.renew(work);
        true
    }

    fn waits_for(&self) -> &'static str {
        "Waiting for the engine."
    }
}
