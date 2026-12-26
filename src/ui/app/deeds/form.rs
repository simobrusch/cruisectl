//! The open form, with what the app knows about it.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use jiff::Timestamp;
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::Style;
use ratatui::text::Line;
use ratatui::widgets::Clear;
use uuid::Uuid;

use super::texts::Taken;
use crate::domain::{Deed, Subject, TextRef};
use crate::ui::app::hints::{Hint, place};
use crate::ui::app::shown::Shown;
use crate::ui::forms::{Form, FormStep};
use crate::ui::hits::{Pane, Target};
use crate::ui::screens::View;
use crate::ui::screens::looks::Looks;
use crate::ui::text::{fit, width};

const GAP: usize = 3;
/// Works in every form whose look has failed.
pub const TRY_AGAIN: KeyEvent = KeyEvent::new(KeyCode::Char('r'), KeyModifiers::CONTROL);

#[derive(Debug)]
pub struct OpenForm {
    pub form: Box<dyn Form>,
    /// The GitHub login for which it was opened.
    pub me: Option<String>,
    /// What it wants to read, and what came of it.
    pub wanted: Option<Subject>,
    pub looks: Looks,
    /// The number of its deed, as long as nobody knows how that ended.
    pub waits_for: Option<u64>,
    /// How the engine knows its text, and the deed with the text of that name.
    pub text: TextRef,
    pub named: Option<Deed>,
    /// The number of the last question about notes.
    pub draft_ask: Option<u64>,
    /// What it wants after the answer to that.
    pub next: Option<FormStep>,
    /// Set once GitHub has taken its deed.
    pub taken: Option<Taken>,
    /// That deed.
    pub sent: Option<Deed>,
    pub shown: Shown,
}

impl OpenForm {
    pub fn new(form: Box<dyn Form>, me: Option<String>) -> Self {
        Self {
            wanted: form.first_look(),
            form,
            me,
            looks: Looks::default(),
            waits_for: None,
            text: Uuid::new_v4().into(),
            named: None,
            draft_ask: None,
            next: None,
            taken: None,
            sent: None,
            shown: Shown::default(),
        }
    }

    /// Names the text that it has now. It keeps its name as long as it's the same.
    pub fn name(&mut self, deed: &Deed) -> TextRef {
        if self.named.as_ref() != Some(deed) {
            if self.named.is_some() {
                self.text.instead.push(self.text.id);
                self.text.id = Uuid::new_v4();
            }
            self.named = Some(deed.clone());
        }
        self.text.notes = self.form.notes_in_text().to_vec();
        self.text.clone()
    }

    pub fn takes_answers(&self, now: Timestamp) -> bool {
        self.shown.takes_answers(now)
    }

    pub fn draw(&self, frame: &mut Frame, body: Rect, view: &View) {
        self.shown.note(view.now);
        frame.render_widget(Clear, body);
        view.hits.add(body, Target::Pane(Pane::Dialog));
        let rows = [Constraint::Fill(1), Constraint::Length(1)];
        let [area, last] = Layout::vertical(rows).areas(body);
        let view = View {
            looks: &self.looks,
            ..*view
        };
        let (text, style, key) = if self.waits_for.is_some() {
            let close = Hint::new("Esc", "Close", Target::key(KeyCode::Esc));
            (
                self.form.waits_for().into(),
                view.theme.active(),
                Some(close),
            )
        } else if let Some((text, style)) = self.state(&view) {
            let again = Hint::new("Ctrl+r", "Try again", Target::Key(TRY_AGAIN));
            (text, style, self.has_failed().then_some(again))
        } else {
            return self.form.draw(frame, body, &view);
        };
        self.form.draw(frame, area, &view);
        if self.waits_for.is_some() {
            // Until there is an answer, a click on the form does nothing.
            view.hits.add(area, Target::Nothing);
        }
        let for_key = key.as_ref().map_or(0, |key| key.width() + GAP);
        let room = usize::from(last.width).saturating_sub(for_key);
        let text = fit(&text, room);
        let used = u16::try_from(width(&text) + GAP).unwrap_or(last.width);
        let columns = [Constraint::Length(used), Constraint::Fill(1)];
        let [left, right] = Layout::horizontal(columns).areas(last);
        frame.render_widget(Line::styled(text, style), left);
        frame.render_widget(
            Line::from_iter(key.iter().flat_map(|key| key.draw(view.theme))),
            right,
        );
        place(view.hits, right, key.iter());
    }

    /// That something for the form is on its way, or why it isn't there.
    fn state(&self, view: &View) -> Option<(String, Style)> {
        let at = self.wanted.as_ref()?;
        self.looks.state(at, view.now, view.theme)
    }

    pub fn has_failed(&self) -> bool {
        let wanted: Vec<Subject> = self.wanted.iter().cloned().collect();
        self.looks.has_failed(&wanted)
    }

    /// Only while nothing is on its way, because that would no longer fit.
    pub fn step(&mut self, step: impl FnOnce(&mut dyn Form) -> FormStep) -> FormStep {
        if self.waits_for.is_some() {
            return FormStep::Stay;
        }
        step(self.form.as_mut())
    }

    /// What it asks now has to be on the screen before the next key.
    pub fn follow_question(&mut self) {
        if self.form.asks_anew() {
            self.shown = Shown::default();
        }
    }

    pub fn on_choice(&mut self, id: &str, is_double: bool) -> FormStep {
        self.step(|form| form.on_choice(id, is_double))
    }

    pub fn on_paste(&mut self, text: &str) {
        self.step(|form| {
            form.on_paste(text);
            FormStep::Stay
        });
    }

    pub fn point(&mut self, text: &str, limit: usize, column: usize) {
        self.step(|form| {
            form.on_point(text, limit, column);
            FormStep::Stay
        });
    }
}
