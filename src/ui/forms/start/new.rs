//! Starts a workflow in steps: the repo, the workflow, the branch, and what the
//! workflow asks for there.

use crossterm::event::{KeyCode, KeyEvent};
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::text::Line;

use super::list::{Entry, List, draw_input};
use super::page::{Page, hint};
use super::values::Values;
use crate::domain::{Content, Deed, Errand, PrId, Repo, Snapshot, StartNames, Subject, Workflows};
use crate::ui::app::hints::Hint;
use crate::ui::forms::{Form, FormStep, Opened};
use crate::ui::screens::View;
use crate::ui::screens::prompt::input::Input;
use crate::ui::text::{clean, width, wrap};

const NO_REPO: &str = "No repo of GitHub is known yet. Connect GitHub first, or wait a moment.";
const NO_WORKFLOW: &str =
    "No workflow here can be started by hand. Its file needs \"workflow_dispatch\" for that.";
const MORE_WORKFLOWS: &str =
    "GitHub has more workflows than these. Start the others on its website.";
/// So much of the last row the app needs for its key.
const FOR_KEY: usize = 20;

pub fn open(pr: Option<&PrId>, s: &Snapshot) -> Result<Opened, String> {
    // Where nobody knows the right, GitHub decides.
    let may_start = |repo: &&Repo| repo.right.may_write() != Some(false);
    if let Some(pr) = pr {
        let repo = s.repos.iter().find(|repo| repo.id == pr.repo);
        if !may_start(&repo.ok_or(NO_REPO)?) {
            let repo = clean(&pr.repo);
            return Err(format!(
                "You may not start workflows in {repo}. Ask for write access."
            ));
        }
    }
    if s.repos.is_empty() {
        return Err(NO_REPO.into());
    }
    let repos: Vec<&Repo> = s.repos.iter().filter(may_start).collect();
    if repos.is_empty() {
        let why = "You may not start workflows in any of your repos. Ask for write access.";
        return Err(why.into());
    }
    let first = pr.map(|pr| pr.repo.as_str());
    let pr = pr.and_then(|id| s.prs.iter().find(|pr| pr.id == *id));
    // The branch of a fork is in another repo, whose name stands in front.
    let branch = pr.map(|pr| &pr.branch).filter(|name| !name.contains(':'));
    Ok(Opened::Form(Box::new(NewForm::new(&repos, first, branch))))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    Repo,
    Workflow,
    Branch,
    Values,
}

/// A workflow by its number, and the branch whose file counts.
type Place = (u64, String);

#[derive(Debug)]
struct NewForm {
    step: Step,
    /// With their default branches.
    repos: Vec<(String, Option<String>)>,
    repo_list: List,
    repo: Option<String>,
    /// `None` until GitHub has answered.
    workflows: Option<List>,
    are_cut: bool,
    workflow: Option<Entry>,
    branch: Input,
    /// Where GitHub was asked for the inputs last.
    asked: Option<Place>,
    /// Whether the user waits for that answer.
    waits: bool,
    /// Where the values are from, and whether the workflow starts from there.
    known: Option<(Place, bool)>,
    values: Values,
    problem: Option<String>,
}

impl NewForm {
    /// Begins in the repo `first`, or in the only one there is.
    fn new(repos: &[&Repo], first: Option<&str>, branch: Option<&String>) -> Self {
        let entries = repos.iter().map(|repo| Entry::new(&repo.id, &repo.id, ""));
        let known = repos.iter();
        let known = known.map(|repo| (repo.id.clone(), repo.default_branch.clone()));
        let mut form = Self {
            step: Step::Repo,
            repos: known.collect(),
            repo_list: List::new(entries.collect()),
            repo: None,
            workflows: None,
            are_cut: false,
            workflow: None,
            branch: Input::default(),
            asked: None,
            waits: false,
            known: None,
            values: Values::default(),
            problem: None,
        };
        let only = match repos {
            [repo] => Some(repo.id.as_str()),
            _ => None,
        };
        if let Some(first) = first.or(only) {
            form.repo_list.choose(first);
            form.take_repo(first);
        }
        if let Some(branch) = branch {
            form.branch.set(branch.clone());
        }
        form
    }

    fn take_repo(&mut self, id: &str) {
        self.step = Step::Workflow;
        if self.repo.as_deref() == Some(id) {
            return;
        }
        let known = self.repos.iter().find(|(repo, _)| repo == id);
        let default = known.and_then(|(_, default)| default.clone());
        self.branch.set(default.unwrap_or_default());
        self.repo = Some(id.into());
        self.workflows = None;
        self.workflow = None;
        self.known = None;
        self.values = Values::default();
    }

    fn take_workflows(&mut self, found: &Workflows) {
        let entries = found.workflows.iter().map(|workflow| {
            let file = workflow.path.rsplit('/').next().unwrap_or_default();
            Entry::new(&workflow.id.to_string(), &workflow.name, file)
        });
        let entries = entries.collect();
        self.are_cut = found.is_cut;
        match &mut self.workflows {
            Some(list) => list.renew(entries),
            None => self.workflows = Some(List::new(entries)),
        }
    }

    fn look_for_workflows(&self) -> Option<Subject> {
        let repo = self.repo.clone()?;
        Some(Subject::Workflows { repo })
    }

    fn list(&mut self) -> Option<&mut List> {
        match self.step {
            Step::Repo => Some(&mut self.repo_list),
            Step::Workflow => self.workflows.as_mut(),
            Step::Branch | Step::Values => None,
        }
    }

    fn go_on(&mut self) -> FormStep {
        self.problem = None;
        match self.step {
            Step::Repo => {
                let Some(id) = self.repo_list.chosen().map(|entry| entry.id.clone()) else {
                    return FormStep::Stay;
                };
                self.take_repo(&id);
                self.look_for_workflows()
                    .map_or(FormStep::Stay, FormStep::Look)
            }
            Step::Workflow => {
                let chosen = self.workflows.as_ref().and_then(List::chosen).cloned();
                if chosen.is_some() {
                    self.workflow = chosen;
                    self.step = Step::Branch;
                }
                FormStep::Stay
            }
            Step::Branch => self.ask_for_inputs(),
            Step::Values => self.send(),
        }
    }

    fn place(&self) -> Option<Place> {
        let workflow = self.workflow.as_ref()?.id.parse().ok()?;
        Some((workflow, self.branch.text().trim().to_string()))
    }

    fn ask_for_inputs(&mut self) -> FormStep {
        let (Some(place), Some(repo)) = (self.place(), self.repo.clone()) else {
            return FormStep::Stay;
        };
        let (workflow, branch) = place.clone();
        if branch.is_empty() {
            self.problem = Some("Type the name of a branch first.".into());
            return FormStep::Stay;
        }
        match &self.known {
            Some((known, can_start)) if *known == place => {
                self.show_values(&branch, *can_start);
            }
            _ => self.waits = true,
        }
        self.asked = Some(place);
        FormStep::Look(Subject::Inputs {
            repo,
            workflow,
            branch,
        })
    }

    fn show_values(&mut self, branch: &str, can_start: bool) {
        self.waits = false;
        if can_start {
            self.step = Step::Values;
        } else {
            self.problem = Some(format!(
                "Choose another branch. The file on \"{}\" can't be started by hand.",
                clean(branch)
            ));
        }
    }

    fn send(&mut self) -> FormStep {
        let (Some(((workflow, branch), true)), Some(repo)) = (self.known.clone(), &self.repo)
        else {
            return FormStep::Stay;
        };
        let repo = repo.clone();
        match self.values.sent() {
            Ok(sent) => {
                let names = self.workflow.as_ref().map(|entry| StartNames {
                    workflow: entry.name.clone(),
                    file: entry.note.clone(),
                    unset: sent.unset,
                });
                let deed = Deed::Start {
                    repo,
                    workflow,
                    branch,
                    inputs: sent.values,
                };
                FormStep::Send(Box::new(Errand {
                    start: names,
                    ..deed.into()
                }))
            }
            Err(why) => {
                self.problem = Some(why);
                FormStep::Stay
            }
        }
    }

    fn go_back(&mut self) -> FormStep {
        self.problem = None;
        self.waits = false;
        self.step = match self.step {
            Step::Values => Step::Branch,
            Step::Branch => {
                self.step = Step::Workflow;
                return self
                    .look_for_workflows()
                    .map_or(FormStep::Stay, FormStep::Look);
            }
            Step::Workflow if self.repos.len() > 1 => Step::Repo,
            Step::Workflow | Step::Repo => return FormStep::Close,
        };
        FormStep::Stay
    }

    /// The branch is another one now, so the answer about the old one is no help.
    fn branch_changed(&mut self) {
        self.waits = false;
        self.problem = None;
    }

    /// Why GitHub's answer isn't here, if that is too long for the last row, where
    /// the app says it.
    fn draw_trouble(&self, frame: &mut Frame, inside: Rect, view: &View) {
        let at = match (self.step, &self.asked, &self.repo) {
            (Step::Workflow, ..) if self.workflows.is_none() => self.look_for_workflows(),
            (Step::Branch, Some((workflow, branch)), Some(repo)) if self.waits => {
                Some(Subject::Inputs {
                    repo: repo.clone(),
                    workflow: *workflow,
                    branch: branch.clone(),
                })
            }
            _ => None,
        };
        let state = at.and_then(|at| view.looks.state(&at, view.now, view.theme));
        let columns = usize::from(inside.width);
        let too_long = |(text, _): &(String, _)| width(text) + FOR_KEY > columns;
        let Some((text, style)) = state.filter(too_long) else {
            return;
        };
        let rows = wrap(&text, columns).into_iter();
        let rows = rows.map(|row| Line::styled(row, style));
        // Below the branch.
        for (line, row) in rows.zip(inside.rows().skip(2)) {
            frame.render_widget(line, row);
        }
    }

    fn title(&self) -> String {
        let repo = clean(self.repo.as_deref().unwrap_or_default());
        let named = |entry: &Entry| format!("\"{}\" ({})", entry.name, entry.note);
        let workflow = self.workflow.as_ref().map_or_else(String::new, named);
        match self.step {
            Step::Repo => "Start a workflow in which repo?".into(),
            Step::Workflow => format!("Which workflow of {repo}?"),
            Step::Branch => format!("Start {workflow} in {repo} from which branch or tag?"),
            Step::Values => {
                let branch = clean(self.branch.text().trim());
                format!("Start {workflow} in {repo} on \"{branch}\"")
            }
        }
    }

    fn about(&self) -> Vec<String> {
        let about = match self.step {
            Step::Workflow => match &self.workflows {
                Some(_) if self.are_cut => MORE_WORKFLOWS.into(),
                Some(list) if list.is_empty() => NO_WORKFLOW.into(),
                _ => String::new(),
            },
            Step::Values => self.values.about(),
            Step::Repo | Step::Branch => String::new(),
        };
        let has_text = !about.is_empty() || self.step == Step::Values;
        has_text.then_some(about).into_iter().collect()
    }

    fn hints(&self) -> Vec<Hint> {
        let next = match self.step {
            Step::Values => "Start",
            _ => "Next",
        };
        let is_first =
            self.step == Step::Repo || self.step == Step::Workflow && self.repos.len() == 1;
        let back = if is_first { "Cancel" } else { "Back" };
        let moves = match self.step {
            Step::Values => !self.values.is_empty(),
            Step::Branch => false,
            Step::Repo | Step::Workflow => true,
        };
        let turns = self.step == Step::Values && self.values.turns();
        let hints = [
            (true, hint("Enter", next, KeyCode::Enter)),
            (turns, hint("\u{2192}", "Next value", KeyCode::Right)),
            (moves, hint("\u{2193}", "Down", KeyCode::Down)),
            (moves, hint("\u{2191}", "Up", KeyCode::Up)),
            (true, hint("Esc", back, KeyCode::Esc)),
        ];
        let hints = hints.into_iter().filter(|(works, _)| *works);
        hints.map(|(_, hint)| hint).collect()
    }
}

impl Form for NewForm {
    fn draw(&self, frame: &mut Frame, area: Rect, view: &View) {
        let page = Page {
            title: &self.title(),
            about: &self.about(),
            problem: self.problem.as_deref(),
            hints: &self.hints(),
        };
        let inside = page.draw(frame, area, view);
        self.draw_trouble(frame, inside, view);
        match self.step {
            Step::Repo => self.repo_list.draw(frame, inside, view),
            Step::Workflow => {
                let list = self.workflows.as_ref().filter(|list| !list.is_empty());
                if let Some(list) = list {
                    list.draw(frame, inside, view);
                }
            }
            Step::Branch => {
                let row = Rect {
                    height: inside.height.min(1),
                    ..inside
                };
                draw_input(frame, row, "Branch > ", &self.branch, view);
            }
            Step::Values => self.values.draw(frame, inside, view),
        }
    }

    fn on_key(&mut self, key: KeyEvent) -> FormStep {
        match key.code {
            KeyCode::Esc => return self.go_back(),
            KeyCode::Enter => return self.go_on(),
            _ => {}
        }
        match self.step {
            Step::Repo | Step::Workflow => {
                if let Some(list) = self.list() {
                    list.on_key(key);
                }
            }
            Step::Branch => {
                let before = self.branch.text().to_string();
                self.branch.on_key(key);
                if self.branch.text() != before {
                    self.branch_changed();
                }
            }
            Step::Values => {
                self.problem = None;
                self.values.on_key(key);
            }
        }
        FormStep::Stay
    }

    fn on_choice(&mut self, id: &str, is_double: bool) -> FormStep {
        if self.step == Step::Values {
            self.problem = None;
            self.values.on_choice(id);
            return FormStep::Stay;
        }
        let was_there = self.list().is_some_and(|list| list.choose(id));
        if was_there && is_double {
            return self.go_on();
        }
        FormStep::Stay
    }

    fn on_point(&mut self, text: &str, limit: usize, column: usize) {
        match self.step {
            Step::Branch => self.branch.point(text, limit, column),
            Step::Values => self.values.on_point(text, limit, column),
            Step::Repo | Step::Workflow => {
                if let Some(list) = self.list() {
                    list.on_point(text, limit, column);
                }
            }
        }
    }

    fn on_paste(&mut self, text: &str) {
        match self.step {
            Step::Branch => {
                self.branch.insert(text);
                self.branch_changed();
            }
            Step::Values => {
                self.problem = None;
                self.values.on_paste(text);
            }
            Step::Repo | Step::Workflow => {
                if let Some(list) = self.list() {
                    list.on_paste(text);
                }
            }
        }
    }

    fn first_look(&self) -> Option<Subject> {
        self.look_for_workflows()
    }

    /// What was typed stays, also if GitHub has something else by now.
    fn on_look(&mut self, content: &Content) {
        match content {
            Content::Workflows(found) => self.take_workflows(found),
            Content::Inputs(found) => {
                let Some(place) = self.asked.clone() else {
                    return;
                };
                let is_other = |known: &(Place, bool)| known.0.0 != place.0;
                if self.known.as_ref().is_some_and(is_other) {
                    self.values = Values::default();
                }
                if let Some(inputs) = &found.inputs {
                    self.values.renew(inputs);
                }
                let can_start = found.inputs.is_some();
                self.known = Some((place.clone(), can_start));
                if self.waits {
                    self.show_values(&place.1, can_start);
                } else if self.step == Step::Values && !can_start {
                    self.step = Step::Branch;
                    self.show_values(&place.1, can_start);
                }
            }
            _ => {}
        }
    }
}
