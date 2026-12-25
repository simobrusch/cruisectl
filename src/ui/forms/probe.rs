//! A form for the tests of what is around it.

use crossterm::event::{KeyCode, KeyModifiers};
use ratatui::text::Line;

use super::*;
use crate::ui::hits::Target;
use crate::ui::screens::prompt::input::Input;

/// `Enter` sends the text as a comment, `Tab` lets the editor have it, `Ctrl+l`
/// reads what others wrote, and `Ctrl+d` the user's own notes.
#[derive(Debug, Default)]
pub struct Probe {
    text: Input,
    seen: usize,
    drafts: usize,
}

pub fn pr() -> PrId {
    PrId {
        repo: "shop/pay".into(),
        number: 87,
    }
}

pub fn comment(text: &str) -> Deed {
    Deed::Comment {
        pr: pr(),
        body: text.into(),
    }
}

impl Form for Probe {
    fn draw(&self, frame: &mut Frame, area: Rect, view: &View) {
        let text = self.text.text();
        let input = Target::Input {
            text: text.into(),
            limit: 40,
        };
        let lines = [
            (format!("text=<{text}>"), input),
            ("Fill in".into(), Target::Choice("thanks".into())),
            ("Send".into(), Target::key(KeyCode::Enter)),
            (format!("seen={}", self.seen), Target::Nothing),
            (format!("drafts={}", self.drafts), Target::Nothing),
        ];
        for (row, (text, target)) in area.rows().zip(lines) {
            view.hits.add(row, target);
            frame.render_widget(Line::raw(text), row);
        }
    }

    fn on_key(&mut self, key: KeyEvent) -> FormStep {
        match key.code {
            KeyCode::Esc => FormStep::Close,
            KeyCode::Enter => FormStep::Send(Box::new(comment(self.text.text()).into())),
            KeyCode::Tab => FormStep::Edit(self.text.text().into()),
            KeyCode::Char('l') if key.modifiers == KeyModifiers::CONTROL => {
                FormStep::Look(Subject::Talk(pr()))
            }
            KeyCode::Char('d') if key.modifiers == KeyModifiers::CONTROL => {
                FormStep::Draft(DraftRequest::Read(pr()))
            }
            _ => {
                self.text.on_key(key);
                FormStep::Stay
            }
        }
    }

    fn on_choice(&mut self, id: &str, _: bool) -> FormStep {
        self.text.set(id.into());
        FormStep::Stay
    }

    fn on_point(&mut self, text: &str, limit: usize, column: usize) {
        self.text.point(text, limit, column);
    }

    fn on_paste(&mut self, text: &str) {
        self.text.insert(text);
    }

    fn on_text(&mut self, text: String) {
        self.text.set(text);
    }

    fn on_look(&mut self, _: &Content) {
        self.seen += 1;
    }

    fn on_draft(&mut self, _: Result<Option<&ReviewDraft>, &str>) -> FormStep {
        self.drafts += 1;
        FormStep::Stay
    }

    fn holds(&self) -> Option<Deed> {
        let text = self.text.text();
        (!text.trim().is_empty()).then(|| comment(text))
    }

    fn on_kept(&mut self, deed: &Deed) -> bool {
        let Deed::Comment { body, .. } = deed else {
            return false;
        };
        self.text.set(body.clone());
        true
    }
}
