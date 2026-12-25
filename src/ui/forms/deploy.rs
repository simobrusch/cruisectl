//! Lets a run go on that waits for an approval, or stops it there.

use std::cell::Cell;

use crossterm::event::{KeyCode, KeyEvent};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};

use super::start::list::{draw_input, row_line, scrolled};
use super::start::page::{Page, draw_long_trouble, hint};
use super::{Form, FormStep, Opened};
use crate::domain::{
    Content, Deed, Deployment, Deployments, Run, RunState, Sha, Snapshot, Subject,
};
use crate::ui::app::hints::Hint;
use crate::ui::hits::Target;
use crate::ui::screens::View;
use crate::ui::screens::prompt::input::Input;
use crate::ui::text::{clean, fit, pad, width};

const NOTHING_WAITS: &str = "Nothing waits for an answer any more.";
const OTHER_RUN: &str = "The run isn't as you saw it any more. Close this and look at it again.";
/// Without a say, nothing else here ends a run that waits.
const WAY_OUT: &str = "To end the run, cancel it on GitHub.";
const NOT_CHOSEN: &str = "Choose an environment first.";
const NOT_YOURS: &str = "Nothing was sent. The reason is above.";
const GAP: &str = "  ";
/// So many letters of a commit are enough to tell it from others.
const SHORT: usize = 7;
/// A name or a title in so many columns leaves room for what stands behind it.
const LONGEST: usize = 60;

/// For a run and whether it may go on.
pub fn open(run: u64, approve: bool, s: &Snapshot) -> Result<Opened, String> {
    let run = s.runs.iter().find(|known| known.id == run);
    let run = run.ok_or("This run isn't in the list any more.")?;
    if run.state != RunState::WaitingForApproval {
        return Err("This run doesn't wait for an approval.".into());
    }
    Ok(Opened::Form(Box::new(DeployForm::new(run, approve))))
}

/// An environment by its number, with the name that the user saw.
type Choice = (u64, String);

#[derive(Debug)]
struct DeployForm {
    repo: String,
    run: u64,
    /// The user has decided about this attempt and commit, and about no other.
    attempt: u32,
    head: Sha,
    approve: bool,
    title: String,
    /// `None` until GitHub has answered.
    seen: Option<Deployments>,
    /// Never changes by itself, or the next key would be about something else.
    chosen: Option<Choice>,
    comment: Input,
    problem: Option<String>,
    top: Cell<usize>,
}

impl DeployForm {
    fn new(run: &Run, approve: bool) -> Self {
        let what = if approve { "Approve" } else { "Reject" };
        let title = format!(
            "{what} {} in {} on {}",
            quoted(&run.workflow),
            clean(&run.repo),
            quoted(&run.branch)
        );
        Self {
            repo: run.repo.clone(),
            run: run.id,
            attempt: run.attempt,
            head: run.head.clone(),
            approve,
            title,
            seen: None,
            chosen: None,
            comment: Input::default(),
            problem: None,
            top: Cell::default(),
        }
    }

    fn look(&self) -> Subject {
        Subject::Deployments {
            repo: self.repo.clone(),
            run: self.run,
        }
    }

    fn is_same_run(&self, seen: &Deployments) -> bool {
        seen.attempt == self.attempt && seen.head == self.head
    }

    /// What was read, unless it is about another attempt.
    fn known(&self) -> Option<&Deployments> {
        self.seen.as_ref().filter(|seen| self.is_same_run(seen))
    }

    fn waiting(&self) -> &[Deployment] {
        self.known().map_or(&[], |known| &known.waiting)
    }

    fn refusal(&self, deployment: &Deployment) -> Option<String> {
        deployment.refusal(self.known().is_some_and(|known| known.is_mine))
    }

    fn place(&self) -> Option<usize> {
        let (id, _) = self.chosen.as_ref()?;
        let mut waiting = self.waiting().iter();
        waiting.position(|its| its.environment == *id)
    }

    fn chosen(&self) -> Option<&Deployment> {
        self.waiting().get(self.place()?)
    }

    fn choose(&mut self, place: usize) {
        let its = self.waiting().get(place);
        let its = its.map(|its| (its.environment, its.name.clone()));
        self.chosen = its.or(self.chosen.take());
        self.problem = None;
    }

    /// Whether the user has a say anywhere here.
    fn has_say(&self) -> bool {
        self.waiting().iter().any(|its| self.refusal(its).is_none())
    }

    fn deed(&self) -> Deed {
        Deed::Deploy {
            repo: self.repo.clone(),
            run: self.run,
            attempt: self.attempt,
            head: self.head.clone(),
            environments: self.chosen.iter().cloned().collect(),
            approve: self.approve,
            comment: self.comment.text().into(),
        }
    }

    fn send(&mut self) -> FormStep {
        let problem = match self.chosen() {
            Some(its) if self.refusal(its).is_none() => {
                self.problem = None;
                return FormStep::Send(Box::new(self.deed().into()));
            }
            Some(_) => NOT_YOURS,
            None if self.waiting().is_empty() => return FormStep::Stay,
            None => NOT_CHOSEN,
        };
        self.problem = Some(problem.into());
        FormStep::Stay
    }

    fn about(&self) -> Vec<String> {
        let Some(seen) = &self.seen else {
            return Vec::new();
        };
        if !self.is_same_run(seen) {
            return vec![OTHER_RUN.into()];
        }
        let commit: String = clean(&seen.head.0).chars().take(SHORT).collect();
        let title = if clean(&seen.title).trim().is_empty() {
            String::new()
        } else {
            format!(", {}", quoted(&seen.title))
        };
        let by = match &seen.started_by {
            _ if seen.is_mine => "Started by you.".into(),
            Some(by) => format!("Started by {}.", clean(by)),
            None => "GitHub doesn't say who started it.".into(),
        };
        let run = format!(
            "This is run {}, attempt {}. Commit {commit}{title}. {by}",
            self.run, self.attempt
        );
        let chosen = self.chosen().map(|its| self.about_one(its));
        let rest = if seen.waiting.is_empty() {
            Some(NOTHING_WAITS.into())
        } else {
            let is_stuck = !self.approve && !self.has_say();
            is_stuck.then(|| WAY_OUT.into())
        };
        [Some(run), chosen, rest].into_iter().flatten().collect()
    }

    /// Who may decide about it, or why the user can't.
    fn about_one(&self, its: &Deployment) -> String {
        if let Some(why) = self.refusal(its) {
            return why;
        }
        let reviewers: Vec<_> = its.reviewers.iter().map(|name| clean(name)).collect();
        let reviewers = format!("One of its reviewers is enough: {}.", reviewers.join(", "));
        let timer = its.timer();
        let timer = timer.map(|timer| format!("Its timer of {timer} counts too."));
        let is_unknown = its.may_approve.is_none();
        let unknown = is_unknown.then(|| "GitHub doesn't say whether you may.".into());
        let parts = [unknown, Some(reviewers), timer].into_iter().flatten();
        parts.collect::<Vec<_>>().join(" ")
    }

    fn hints(&self) -> Vec<Hint> {
        let what = if self.approve { "Approve" } else { "Reject" };
        let can_send = self.chosen().is_some_and(|its| self.refusal(its).is_none());
        let moves = self.waiting().len() > 1 || self.chosen().is_none() && self.has_say();
        let hints = [
            (can_send, hint("Enter", what, KeyCode::Enter)),
            (moves, hint("\u{2193}", "Down", KeyCode::Down)),
            (moves, hint("\u{2191}", "Up", KeyCode::Up)),
            (true, hint("Esc", "Cancel", KeyCode::Esc)),
        ];
        let hints = hints.into_iter().filter(|(works, _)| *works);
        hints.map(|(_, hint)| hint).collect()
    }

    fn draw_list(&self, frame: &mut Frame, area: Rect, view: &View) {
        let waiting = self.waiting();
        let names = waiting.iter().map(|its| width(&clean(&its.name)));
        let names = names.max().unwrap_or(0).min(usize::from(area.width) / 2);
        let place = self.place();
        let top = scrolled(&self.top, place.unwrap_or(0), waiting.len(), area.height);
        let shown = waiting.iter().enumerate().skip(top);
        for ((index, its), row) in shown.zip(area.rows()) {
            let name = pad(&fit(&clean(&its.name), names), names);
            let text = format!("{name}{GAP}{}", note(its));
            let line = row_line(&text, place == Some(index), row.width, view.theme);
            frame.render_widget(line, row);
            let target = Target::Choice(its.environment.to_string());
            view.hits.add(row, target);
        }
    }
}

/// A name or a title that somebody else chose. They can't end the quotes, or the rest
/// could pass for words of ours.
fn quoted(text: &str) -> String {
    let text = clean(text).replace(is_like_a_quote, "'");
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    format!("\"{}\"", fit(&text, LONGEST))
}

/// Whether a reader could take it for the sign that ends a quotation.
fn is_like_a_quote(c: char) -> bool {
    matches!(
        c,
        '"' | '\u{ab}'
            | '\u{bb}'
            | 'ʺ'
            | '\u{2dd}'
            | '\u{2ee}'
            | '\u{2f5}'
            | '\u{2f6}'
            | '\u{5f4}'
            | '\u{201c}'..='\u{201f}'
            | '\u{2033}'
            | '\u{2034}'
            | '\u{2036}'
            | '\u{2037}'
            | '\u{2057}'
            | '\u{275d}'
            | '\u{275e}'
            | '\u{2e42}'
            | '\u{3003}'
            | '\u{301d}'..='\u{301f}'
            | '\u{ff02}'
            | '\u{1f676}'..='\u{1f678}'
    )
}

/// A few words about what the environment waits for.
fn note(its: &Deployment) -> String {
    match (its.reviewers.is_empty(), its.timer(), its.may_approve) {
        (true, Some(timer), _) => format!("only a timer, {timer}"),
        (true, None, _) => "a rule outside GitHub".into(),
        (false, _, Some(true)) => "waits for you".into(),
        (false, _, Some(false)) => "waits for somebody else".into(),
        (false, _, None) => "waits for a reviewer".into(),
    }
}

impl Form for DeployForm {
    fn draw(&self, frame: &mut Frame, area: Rect, view: &View) {
        let page = Page {
            title: &self.title,
            about: &self.about(),
            problem: self.problem.as_deref(),
            hints: &self.hints(),
        };
        let inside = page.draw(frame, area, view);
        if self.seen.is_none() {
            draw_long_trouble(frame, inside, &self.look(), view);
            return;
        }
        if !self.has_say() {
            return self.draw_list(frame, inside, view);
        }
        let row = Constraint::Length(1);
        let [comment, _, list] = Layout::vertical([row, row, Constraint::Fill(1)]).areas(inside);
        draw_input(frame, comment, "Comment > ", &self.comment, view);
        self.draw_list(frame, list, view);
    }

    fn on_key(&mut self, key: KeyEvent) -> FormStep {
        match key.code {
            KeyCode::Esc => return FormStep::Close,
            KeyCode::Enter => return self.send(),
            KeyCode::Down => {
                let last = self.waiting().len().saturating_sub(1);
                self.choose(self.place().map_or(0, |place| (place + 1).min(last)));
            }
            KeyCode::Up => {
                self.choose(self.place().map_or(0, |place| place.saturating_sub(1)));
            }
            _ if self.has_say() => self.comment.on_key(key),
            _ => {}
        }
        FormStep::Stay
    }

    fn on_choice(&mut self, id: &str, is_double: bool) -> FormStep {
        let mut waiting = self.waiting().iter();
        let place = waiting.position(|its| its.environment.to_string() == id);
        let Some(place) = place else {
            return FormStep::Stay;
        };
        self.choose(place);
        if is_double {
            return self.send();
        }
        FormStep::Stay
    }

    fn on_point(&mut self, text: &str, limit: usize, column: usize) {
        self.comment.point(text, limit, column);
    }

    fn on_paste(&mut self, text: &str) {
        if self.has_say() {
            self.comment.insert(text);
        }
    }

    fn first_look(&self) -> Option<Subject> {
        Some(self.look())
    }

    fn on_look(&mut self, content: &Content) {
        let Content::Deployments(found) = content else {
            return;
        };
        let is_first = self.seen.replace(found.clone()).is_none();
        if self.known().is_none() {
            return;
        }
        if let Some(place) = self.place() {
            // It can have another name by now, which the user sees.
            let problem = self.problem.take();
            self.choose(place);
            self.problem = problem;
        } else if let Some((_, name)) = self.chosen.take() {
            self.problem = Some(format!("{} doesn't wait any more.", quoted(&name)));
        } else if is_first {
            let mut waiting = self.waiting().iter();
            let mine = waiting.position(|its| self.refusal(its).is_none());
            self.choose(mine.unwrap_or(0));
        }
    }

    fn holds(&self) -> Option<Deed> {
        Some(self.deed()).filter(Deed::has_text)
    }

    /// Only for the same attempt and the same answer. Another environment isn't chosen
    /// for it.
    fn on_kept(&mut self, deed: &Deed) -> bool {
        let Deed::Deploy {
            repo,
            run,
            attempt,
            environments,
            approve,
            comment,
            ..
        } = deed
        else {
            return false;
        };
        let is_ours =
            (repo, *run, *attempt, *approve) == (&self.repo, self.run, self.attempt, self.approve);
        if is_ours {
            self.comment.set(comment.clone());
            self.chosen = environments.first().cloned();
        }
        is_ours
    }
}
