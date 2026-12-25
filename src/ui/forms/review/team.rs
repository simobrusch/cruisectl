//! Sends a pull request to the team: no draft any more, and with reviewers.

use crossterm::event::{KeyCode, KeyEvent};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::text::{Line, Span};

use crate::domain::{
    Cleanliness, Deed, Effort, Errand, Pr, PrId, Sha, Snapshot, in_quotes, is_copilot,
};
use crate::ui::app::hints::Hint;
use crate::ui::forms::fields::{Fields, SEND, short};
use crate::ui::forms::merge::doubts;
use crate::ui::forms::start::page::{Page, hint};
use crate::ui::forms::{After, Form, FormStep, Opened};
use crate::ui::hits::Target;
use crate::ui::screens::View;
use crate::ui::text::{clean, width};

const PEOPLE: &str = "Reviewers";
const COPILOT: &str = "Copilot";
const EFFORTS: [(Option<Effort>, &str); 4] = [
    (None, "No"),
    (Some(Effort::Lite), "Lite"),
    (Some(Effort::Balanced), "Balanced"),
    (Some(Effort::Max), "Max"),
];
/// More names don't help to find one.
const MOST_NAMES: usize = 8;
const HOW: &str = "Names of people or teams, such as lena or shop/payments, with commas between \
    them. A review by Copilot can cost money, so it has a question of its own.";
const NOT_HERE: &str = "Choose Copilot below, it can cost money.";
const NOBODY: &str = "Name a reviewer first.";

pub fn open(pr: &Pr, head: &Sha, s: &Snapshot) -> Opened {
    Opened::Form(Box::new(TeamForm::new(pr, head, s)))
}

#[derive(Debug)]
struct TeamForm {
    pr: PrId,
    name: String,
    head: Sha,
    is_draft: bool,
    clean: Cleanliness,
    /// Who has to do with the repo, without those who are asked already.
    known: Vec<String>,
    fields: Fields,
    problem: Option<String>,
}

impl TeamForm {
    fn new(pr: &Pr, head: &Sha, s: &Snapshot) -> Self {
        let copilot = EFFORTS.map(|(_, name)| name).into();
        Self {
            pr: pr.id.clone(),
            name: in_quotes(&pr.title),
            head: head.clone(),
            is_draft: pr.draft,
            clean: pr.clean.clone(),
            known: known(pr, s),
            fields: Fields::default()
                .line(PEOPLE, "")
                .choice(COPILOT, copilot, 0),
            problem: None,
        }
    }

    fn people(&self) -> Vec<String> {
        let mut people: Vec<String> = Vec::new();
        let names = self.fields.text(PEOPLE).split([',', ' ']);
        for name in names.map(|name| name.trim().trim_start_matches('@')) {
            let is_there = people.iter().any(|known| known.eq_ignore_ascii_case(name));
            if !name.is_empty() && !is_there {
                people.push(name.into());
            }
        }
        people
    }

    fn effort(&self) -> Option<Effort> {
        EFFORTS.get(self.fields.chosen(COPILOT)?)?.0
    }

    fn copilot(&self) -> Option<Deed> {
        let (pr, head) = (self.pr.clone(), self.head.clone());
        let effort = self.effort()?;
        Some(Deed::AskCopilot { pr, head, effort })
    }

    fn errand(&self) -> Option<Errand> {
        let (pr, head) = (self.pr.clone(), self.head.clone());
        let ready = self.is_draft.then(|| Deed::SetDraft {
            pr: pr.clone(),
            head: head.clone(),
            draft: false,
        });
        let people = self.people();
        let ask = (!people.is_empty()).then_some(Deed::AskReviewers { pr, head, people });
        match (ready, ask) {
            (Some(deed), then) => Some(Errand {
                then,
                ..deed.into()
            }),
            (None, Some(deed)) => Some(deed.into()),
            (None, None) => self.copilot().map(Into::into),
        }
    }

    fn send(&mut self) -> FormStep {
        if self.people().iter().any(|name| is_copilot(name)) {
            self.problem = Some(NOT_HERE.into());
            return FormStep::Stay;
        }
        match self.errand() {
            Some(errand) => FormStep::Send(Box::new(errand)),
            None => {
                self.problem = Some(NOBODY.into());
                FormStep::Stay
            }
        }
    }

    /// Adds the name, or takes it out again.
    fn turn(&mut self, name: &str) {
        let mut people = self.people();
        let place = people.iter().position(|known| known == name);
        match place {
            Some(at) => {
                people.remove(at);
            }
            None => people.push(name.into()),
        }
        self.fields.set(PEOPLE, &people.join(", "));
    }

    fn about(&self) -> Vec<String> {
        let what = if self.is_draft {
            "It is a draft now. Others get a message once it isn't."
        } else {
            "It is no draft any more."
        };
        let mut about = vec![format!("Commit {}. {what}", short(&self.head))];
        about.extend(doubts(&self.clean, &self.head));
        about.push(HOW.into());
        about
    }

    fn hints(&self) -> Vec<Hint> {
        let send = Hint::new("Ctrl+s", "Send", Target::Key(SEND));
        let close = hint("Esc", "Cancel", KeyCode::Esc);
        let fields = self.fields.hints().into_iter();
        [send].into_iter().chain(fields).chain([close]).collect()
    }
}

/// The logins of those who wrote or reviewed something in the repo. An AI among the
/// authors can't be told from a person here, and GitHub refuses what it can't ask.
fn known(pr: &Pr, s: &Snapshot) -> Vec<String> {
    let me = s.github_me.as_ref();
    let mut known: Vec<String> = Vec::new();
    for other in s.prs.iter().filter(|other| other.id.repo == pr.id.repo) {
        let people = other.reviewers.iter().filter(|review| review.ai.is_none());
        let reviewers = people.map(|review| &review.person);
        for person in [&other.author].into_iter().chain(reviewers) {
            let is_out = person.id == pr.author.id || me.is_some_and(|me| me.id == person.id);
            let is_asked = pr
                .reviewers
                .iter()
                .any(|review| review.person.id == person.id);
            let name = clean(&person.name);
            if !is_out && !is_asked && !is_copilot(&name) && !known.contains(&name) {
                known.push(name);
            }
        }
    }
    known.sort_by_key(|name| name.to_lowercase());
    known.truncate(MOST_NAMES);
    known
}

impl Form for TeamForm {
    fn draw(&self, frame: &mut Frame, area: Rect, view: &View) {
        let page = Page {
            title: &format!("Send {} {} to the team", self.pr, self.name),
            about: &self.about(),
            problem: self.problem.as_deref(),
            hints: &self.hints(),
        };
        let inside = page.draw(frame, area, view);
        let rows = [
            Constraint::Length(2),
            Constraint::Length(1),
            Constraint::Fill(1),
        ];
        let [fields, _, names] = Layout::vertical(rows).areas(inside);
        self.fields.draw(frame, fields, view);
        if self.known.is_empty() {
            return;
        }
        let title = "Known here: ";
        let mut line = vec![Span::styled(title, view.theme.dim())];
        let mut parts = vec![(width(title), None)];
        for name in &self.known {
            line.extend([Span::styled(name.clone(), view.theme.key()), "  ".into()]);
            parts.extend([(width(name), Some(Target::Choice(name.clone()))), (2, None)]);
        }
        frame.render_widget(Line::from(line), names);
        if let Some(row) = names.rows().next() {
            view.hits.add_row(row, parts);
        }
    }

    fn on_key(&mut self, key: KeyEvent) -> FormStep {
        self.problem = None;
        if key.code == KeyCode::Esc {
            return FormStep::Close;
        } else if key == SEND {
            return self.send();
        }
        self.fields.on_key(key);
        FormStep::Stay
    }

    fn on_choice(&mut self, id: &str, _: bool) -> FormStep {
        if !self.fields.on_choice(id) && self.known.iter().any(|name| name == id) {
            self.turn(id);
        }
        FormStep::Stay
    }

    fn on_point(&mut self, text: &str, limit: usize, column: usize) {
        self.fields.on_point(text, limit, column);
    }

    fn on_paste(&mut self, text: &str) {
        self.fields.on_paste(text);
    }

    /// Copilot is asked after the others, with a question of its own.
    fn after(&self) -> Vec<After> {
        let is_alone = self
            .errand()
            .is_some_and(|errand| matches!(errand.deed, Deed::AskCopilot { .. }));
        let copilot = self.copilot().filter(|_| !is_alone);
        copilot.into_iter().map(After::Deed).collect()
    }
}
