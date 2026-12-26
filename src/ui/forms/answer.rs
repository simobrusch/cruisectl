//! What the user tells an agent that builds a story by itself.

use std::cell::Cell;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use jiff::Timestamp;
use ratatui::Frame;
use ratatui::layout::Rect;

use super::start::page::{Page, hint};
use super::text::draw_text;
use super::{Form, FormStep};
use crate::domain::work::{UserWish, WorkId, WorkRequest, WorkView};
use crate::domain::{BAR, quoted};
use crate::ui::app::hints::Hint;
use crate::ui::hits::Target;
use crate::ui::screens::View;
use crate::ui::screens::post::Area;
use crate::ui::screens::words::POINT;
use crate::ui::text::{clean, wrap_quoted};

const MOST: usize = 10_000;
const EMPTY: &str = "Write something first.";
const OTHER: &str = "The question is another one now. Read it, then send your answer again.";
const NO_QUESTION: &str = "It asks nothing now. Send this only if something should still change.";
const NOT_NOW: &str = "It takes no answer now. Ctrl+e opens your text in an editor, to copy it.";
/// The rows for the title, the problem, the keys and a blank one.
const FIXED_ROWS: u16 = 4;
/// However long the question is, the answer gets so many.
const ROWS_OF_TEXT: u16 = 4;
const TOO_LONG: &str = "An answer has at most 10,000 characters. Make it shorter.";

#[derive(Debug)]
struct AnswerForm {
    work: WorkId,
    /// Since when the work was as the user has seen it.
    seen: Timestamp,
    /// Its name, which is safe to show.
    story: String,
    title: String,
    /// In lines. Those of others have a bar.
    about: Vec<String>,
    /// The first visible row of them, and the last one that can be the first.
    top: Cell<usize>,
    last_top: Cell<usize>,
    /// How many rows of them are visible.
    room: Cell<usize>,
    text: Area,
    problem: Option<&'static str>,
    /// The engine has refused the answer, and nothing newer is known since.
    is_refused: bool,
    /// Whether the work takes an answer, as far as is known.
    is_open: bool,
}

/// `story` is its name, and it is safe to show.
pub fn open(work: &WorkView, story: &str) -> Box<dyn Form> {
    Box::new(AnswerForm {
        work: work.id,
        seen: work.since,
        story: story.into(),
        title: title(work, story),
        about: question(work),
        top: Cell::default(),
        last_top: Cell::default(),
        room: Cell::new(1),
        text: Area::new(String::new()),
        problem: None,
        is_refused: false,
        is_open: true,
    })
}

fn title(work: &WorkView, story: &str) -> String {
    let agent = work.agent.as_deref().map_or("the agent".into(), clean);
    match work.hold {
        Some(_) => format!("Answer {agent} about {story}"),
        None => format!("Tell {agent} what to change in {story}"),
    }
}

/// All of what a work asks, in lines that are safe to show. Those that an agent or another
/// program wrote have a bar, or they could pass for words of ours.
pub fn question(work: &WorkView) -> Vec<String> {
    let Some(hold) = &work.hold else {
        return Vec::new();
    };
    let details = hold.details().into_iter();
    let details = details.map(|text| format!("{POINT}{}", clean(&text)));
    [clean(&hold.to_string())]
        .into_iter()
        .chain(details)
        .chain(marked(&hold.unsaid()))
        .collect()
}

/// These texts of others in lines, each behind a bar.
pub fn marked(texts: &[String]) -> Vec<String> {
    let lines = |text: &String| {
        let text = quoted(text);
        text.lines().map(clean_line).collect::<Vec<_>>()
    };
    texts.iter().flat_map(lines).collect()
}

/// The bar of a blank line ends with a space.
fn clean_line(line: &str) -> String {
    let text = line.strip_prefix(BAR).unwrap_or(line);
    format!("{BAR}{}", clean(text))
}

impl AnswerForm {
    /// Shows what the work asks now, and forgets the old question. The answer stays.
    fn renew(&mut self, work: Option<&WorkView>) {
        let open = work.filter(|work| work.can_be_told());
        self.is_open = open.is_some();
        self.about = open.map(question).unwrap_or_default();
        self.top.set(0);
        if let Some(work) = open {
            self.seen = work.since;
            self.title = title(work, &self.story);
            self.is_refused = false;
        }
        self.problem = Some(match open.map(|work| &work.hold) {
            Some(Some(_)) => OTHER,
            Some(None) => NO_QUESTION,
            None => NOT_NOW,
        });
    }

    /// The rows of the question that are visible. The rest is one key away.
    fn visible(&self, area: Rect) -> Vec<String> {
        let columns = usize::from(area.width);
        let rows = self
            .about
            .iter()
            .flat_map(|line| wrap_quoted(line, columns));
        let rows: Vec<String> = rows.collect();
        let room = area.height.saturating_sub(FIXED_ROWS + ROWS_OF_TEXT).max(1);
        let room = usize::from(room);
        self.room.set(room);
        self.last_top.set(rows.len().saturating_sub(room));
        self.top.set(self.top.get().min(self.last_top.get()));
        rows.into_iter().skip(self.top.get()).take(room).collect()
    }

    fn hints(&self) -> Vec<Hint> {
        let ctrl = |keys: &str, what, c| {
            let event = KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL);
            Hint::new(keys, what, Target::Key(event))
        };
        let top = self.top.get();
        let below = top < self.last_top.get();
        [
            Some(ctrl("Ctrl+s", "Send", 's')),
            below.then(|| hint("PgDn", "Read on", KeyCode::PageDown)),
            (top > 0).then(|| hint("PgUp", "Back", KeyCode::PageUp)),
            Some(ctrl("Ctrl+e", "Editor", 'e')),
            Some(hint("Esc", "Cancel", KeyCode::Esc)),
        ]
        .into_iter()
        .flatten()
        .collect()
    }

    fn send(&mut self) -> FormStep {
        if !self.is_open {
            self.problem = Some(NOT_NOW);
            return FormStep::Stay;
        }
        let text = self.text.text().trim();
        self.problem = match text.chars().count() {
            0 => Some(EMPTY),
            count if count > MOST => Some(TOO_LONG),
            _ => {
                return FormStep::Tell(Box::new(WorkRequest::Tell {
                    work: self.work,
                    seen: self.seen,
                    what: UserWish::SendBack(text.into()),
                }));
            }
        };
        FormStep::Stay
    }
}

impl Form for AnswerForm {
    fn draw(&self, frame: &mut Frame, area: Rect, view: &View) {
        let about = self.visible(area);
        let page = Page {
            title: &self.title,
            about: &about,
            problem: self.problem,
            hints: &self.hints(),
        };
        let area = page.draw(frame, area, view);
        draw_text(
            frame,
            area,
            &self.text,
            "Say what the agent should do.",
            view,
        );
    }

    fn on_key(&mut self, key: KeyEvent) -> FormStep {
        if key.modifiers == KeyModifiers::CONTROL {
            match key.code {
                KeyCode::Char('s') => return self.send(),
                KeyCode::Char('e') => return FormStep::Edit(self.text.text().into()),
                _ => {}
            }
        }
        if key.code == KeyCode::Esc {
            return FormStep::Close;
        }
        // A row stays, so that nobody loses the place.
        let page = self.room.get().saturating_sub(1).max(1);
        let top = self.top.get();
        match key.code {
            KeyCode::PageDown => self.top.set((top + page).min(self.last_top.get())),
            KeyCode::PageUp => self.top.set(top.saturating_sub(page)),
            _ => {}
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

    fn has_unkept_text(&self) -> bool {
        !self.text.text().trim().is_empty()
    }

    fn on_refusal(&mut self) {
        self.is_refused = true;
    }

    fn on_works(&mut self, works: &[WorkView]) -> bool {
        let work = works.iter().find(|work| work.id == self.work);
        let is_as_seen = work.is_some_and(|work| work.since == self.seen && work.can_be_told());
        let is_still_closed = !self.is_open && !work.is_some_and(WorkView::can_be_told);
        if !self.is_refused || is_as_seen || is_still_closed {
            return false;
        }
        self.renew(work);
        true
    }

    fn waits_for(&self) -> &'static str {
        "Waiting for the engine."
    }
}
