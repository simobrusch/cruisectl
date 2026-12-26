//! What the user tells an agent that builds a story by itself.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use jiff::Timestamp;
use ratatui::Frame;
use ratatui::layout::Rect;

use super::start::page::{Page, hint};
use super::text::draw_text;
use super::{Form, FormStep};
use crate::domain::work::{UserWish, WorkId, WorkRequest, WorkView};
use crate::ui::app::hints::Hint;
use crate::ui::hits::Target;
use crate::ui::screens::View;
use crate::ui::screens::post::Area;
use crate::ui::text::clean;

const MOST: usize = 10_000;
const EMPTY: &str = "Write something first.";
const TOO_LONG: &str = "An answer has at most 10,000 characters. Make it shorter.";

#[derive(Debug)]
struct AnswerForm {
    work: WorkId,
    /// Since when the work was as the user has seen it.
    seen: Timestamp,
    title: String,
    about: Vec<String>,
    text: Area,
    problem: Option<&'static str>,
}

/// `story` is its name, and it is safe to show.
pub fn open(work: &WorkView, story: &str) -> Box<dyn Form> {
    let agent = work.agent.as_deref().map_or("the agent".into(), clean);
    let title = match work.hold {
        Some(_) => format!("Answer {agent} about {story}"),
        None => format!("Tell {agent} what to change in {story}"),
    };
    let one_line = |text: String| {
        let words: Vec<&str> = text.split_whitespace().collect();
        clean(&words.join(" "))
    };
    let hold = work.hold.iter();
    let about = hold.flat_map(|hold| [hold.to_string(), hold.unsaid().join(" ")]);
    let about = about.map(one_line).filter(|text| !text.is_empty());
    Box::new(AnswerForm {
        work: work.id,
        seen: work.since,
        title,
        about: about.collect(),
        text: Area::new(String::new()),
        problem: None,
    })
}

impl AnswerForm {
    fn send(&mut self) -> FormStep {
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
        let ctrl = |keys: &str, what, c| {
            let event = KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL);
            Hint::new(keys, what, Target::Key(event))
        };
        let page = Page {
            title: &self.title,
            about: &self.about,
            problem: self.problem,
            hints: &[
                ctrl("Ctrl+s", "Send", 's'),
                ctrl("Ctrl+e", "Editor", 'e'),
                hint("Esc", "Cancel", KeyCode::Esc),
            ],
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

    fn waits_for(&self) -> &'static str {
        "Waiting for the engine."
    }
}
