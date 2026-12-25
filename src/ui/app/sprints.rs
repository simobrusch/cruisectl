//! Creating, starting and completing sprints: what the user picks and fills in,
//! and what the engine says about it.

mod form;
mod words;

use crossterm::event::KeyEvent;
use jiff::Timestamp;

pub(super) use self::form::SprintBox;
use self::form::Wish;
use self::words::Named;
use super::dialogs::{Dialog, UNCHANGED};
use super::menu::Menu;
use super::questions::Question;
use super::{App, Effect, Engine, Note};
use crate::domain::{Right, Sprint, SprintAnswer, SprintReport, SprintRequest};
use crate::protocol::ToEngine;
use crate::ui::SprintCmd;
use crate::ui::hits::{Plan, SprintStep, Target};
use crate::ui::screens::{NO_SPRINTS, Way, may_not};

const NONE_ACTIVE: &str = "No sprint is active, so there is none to complete.";
const NONE_TO_START: &str = "There is no sprint to start. Create one with :sprint create.";
const NO_DATA: &str = "There is no board yet. Try again in a moment.";
const STILL_ON_ITS_WAY: &str = "This is still on its way. You'll see here how it ends.";
const LOOK_AGAIN: &str = "Look at the sprint again?";

/// A question about a sprint that the engine hasn't answered.
#[derive(Debug)]
pub(super) struct Asked {
    ask: u64,
    /// If it changes something: what is unclear without an answer.
    change: Option<String>,
}

/// What the user said yes to.
#[derive(Debug, Clone)]
pub(super) enum Yes {
    /// They know what is still open in the sprint.
    GoOn(Box<SprintReport>),
    Look(u64),
    /// The whole team sees that it starts.
    Start(Box<SprintRequest>),
}

impl App {
    /// Everything that can be done with sprints, for the key and the header.
    pub(super) fn open_sprints(&mut self) -> Vec<Effect> {
        let Some(sprints) = self.sprints_to_change() else {
            return Vec::new();
        };
        let create = ("Create a sprint".into(), Target::Sprint(SprintStep::Create));
        let steps = steps(&sprints, true).chain(steps(&sprints, false));
        let entries = steps.chain([create]).collect();
        let menu = Menu::new("Sprints", entries, self.subject());
        self.dialogs.extend(menu.map(Dialog::Menu));
        Vec::new()
    }

    /// For a typed command. It asks which sprint only if there are several.
    pub(super) fn run_on_sprints(&mut self, cmd: SprintCmd) -> Vec<Effect> {
        let Some(sprints) = self.sprints_to_change() else {
            return Vec::new();
        };
        let (is_active, none, title) = match cmd {
            SprintCmd::Create => return self.on_sprint_step(SprintStep::Create),
            SprintCmd::Start => (false, NONE_TO_START, "Start which sprint?"),
            SprintCmd::Close => (true, NONE_ACTIVE, "Complete which sprint?"),
        };
        let entries: Vec<_> = steps(&sprints, is_active).collect();
        match &entries[..] {
            [] => self.messages.inform(none),
            [(_, Target::Sprint(step))] => return self.on_sprint_step(*step),
            _ => {
                let menu = Menu::new(title, entries, self.subject());
                self.dialogs.extend(menu.map(Dialog::Menu));
            }
        }
        Vec::new()
    }

    /// Lists where the stories can go. `false` if they can go nowhere, which the
    /// screen explains.
    pub(super) fn choose_sprint(&mut self) -> bool {
        let ways = self.ways();
        if !ways.is_empty() && self.engine != Engine::Connected {
            self.note = Some(Note::NoEngine);
            return true;
        }
        let entry = |(way, plan): (Way, _)| (way.label, Target::ToSprint(way.name, Box::new(plan)));
        let entries = ways.into_iter().map(entry).collect();
        let subject = self.subject();
        let name = subject.name().unwrap_or_else(|| "it".into());
        let menu = Menu::new(format!("Move {name} to"), entries, subject);
        let has_ways = menu.is_some();
        self.dialogs.extend(menu.map(Dialog::Menu));
        has_ways
    }

    fn ways(&self) -> Vec<(Way, Plan)> {
        let page = self.pages.get(self.open).filter(|_| self.detail.is_none());
        let Some((page, s)) = page.zip(self.snapshot.as_ref()) else {
            return Vec::new();
        };
        let with_plan = |way: Way| {
            let plan = Plan::new(way.action.clone(), s);
            (way, plan)
        };
        page.screen.ways(s).into_iter().map(with_plan).collect()
    }

    /// The same as a drop on the name of the sprint. The name counts too, because
    /// it is what the user chose.
    pub(super) fn move_to_sprint(&mut self, name: &str, plan: &Plan) -> Vec<Effect> {
        let is_same = |(way, now): &(Way, Plan)| way.name == name && now == plan;
        if !self.ways().iter().any(is_same) {
            self.say_changed();
            return Vec::new();
        }
        let page = self.pages.get(self.open);
        let drags = page.and_then(|page| page.screen.drags());
        if let Some((drags, s)) = drags.zip(self.snapshot.as_ref()) {
            drags.on_drop(&plan.action, s);
        }
        self.dispatch(vec![Effect::act(plan.action.clone())])
    }

    /// Those of the board. `None` if nothing can be done with them, which the user
    /// then knows.
    fn sprints_to_change(&mut self) -> Option<Vec<Sprint>> {
        if self.engine != Engine::Connected {
            self.note = Some(Note::NoEngine);
            return None;
        }
        let why = match &self.snapshot {
            None => NO_DATA.into(),
            Some(s) if !s.board.has_sprints() => NO_SPRINTS.into(),
            Some(s) => match s.denies_sprints() {
                Some(project) => may_not(Right::Sprints, project),
                None => return Some(s.sprints.clone()),
            },
        };
        self.messages.inform(&why);
        None
    }

    /// All of the board, as far as they are known.
    fn sprints(&self) -> &[Sprint] {
        self.snapshot.as_ref().map_or(&[], |s| &s.sprints)
    }

    fn named(&self, id: u64, name: &str) -> Named {
        Named::new(id, name, self.sprints())
    }

    pub(super) fn on_sprint_step(&mut self, step: SprintStep) -> Vec<Effect> {
        let name = |id: u64, app: &Self| {
            let sprint = app.sprints().iter().find(|sprint| sprint.id == id);
            app.named(id, sprint.map_or("the sprint", |sprint| &sprint.name))
        };
        let (title, name, request) = match step {
            SprintStep::Create => {
                let name = words::next_name(self.sprints());
                self.show_sprint(SprintBox::create(&name));
                return Vec::new();
            }
            SprintStep::Start(id) => {
                let name = name(id, self);
                let request = SprintRequest::BeforeStart { sprint: id };
                (name.start(), name.in_text(), request)
            }
            SprintStep::Complete(id) => {
                let name = name(id, self);
                let request = SprintRequest::BeforeEnd { sprint: id };
                (name.complete(), name.in_text(), request)
            }
        };
        self.show_sprint(SprintBox::look(title));
        self.ask_about_sprint(request, format!("Looking at {name}..."), None)
    }

    fn show_sprint(&mut self, sprint: SprintBox) {
        self.close_sprint_box();
        self.dialogs.push_front(Dialog::Sprint(Box::new(sprint)));
    }

    fn sprint_box(&mut self) -> Option<&mut SprintBox> {
        self.dialogs.iter_mut().find_map(|dialog| match dialog {
            Dialog::Sprint(sprint) => Some(&mut **sprint),
            _ => None,
        })
    }

    fn close_sprint_box(&mut self) {
        self.dialogs
            .retain(|dialog| !matches!(dialog, Dialog::Sprint(_)));
    }

    /// `waiting` is what the box says until the answer is there.
    fn ask_about_sprint(
        &mut self,
        request: SprintRequest,
        waiting: String,
        change: Option<String>,
    ) -> Vec<Effect> {
        if self.engine != Engine::Connected {
            self.note = Some(Note::NoEngine);
            return Vec::new();
        }
        self.last_ask += 1;
        let ask = self.last_ask;
        self.sprints_asked.push(Asked { ask, change });
        if let Some(sprint) = self.sprint_box() {
            sprint.wait(ask, waiting, request.clone());
        }
        vec![Effect::Send(ToEngine::Sprint {
            ask,
            account: self.account(),
            request: Box::new(request),
        })]
    }

    pub(super) fn on_sprint_key(&mut self, event: KeyEvent, now: Timestamp) -> Vec<Effect> {
        let zone = self.time_zone.clone();
        let Some(sprint) = self.sprint_box() else {
            return Vec::new();
        };
        match sprint.on_key(event, now, &zone) {
            Wish::Nothing => Vec::new(),
            Wish::Close => {
                let waits_for = sprint.waits_for();
                let mut asked = self.sprints_asked.iter();
                let is_under_way =
                    asked.any(|asked| Some(asked.ask) == waits_for && asked.change.is_some());
                self.close_sprint_box();
                self.messages.inform(if is_under_way {
                    STILL_ON_ITS_WAY
                } else {
                    UNCHANGED
                });
                Vec::new()
            }
            Wish::Send(request) => self.change_sprint(*request),
        }
    }

    fn change_sprint(&mut self, request: SprintRequest) -> Vec<Effect> {
        let (doing, name, done) = match &request {
            SprintRequest::Create { name, .. } => ("Creating", words::named(name), "created"),
            SprintRequest::Start { seen, .. } => {
                let name = self.named(seen.id, &seen.name).in_text();
                ("Starting", name, "started")
            }
            SprintRequest::Complete { seen, .. } => {
                let name = self.named(seen.sprint.id, &seen.sprint.name).in_text();
                ("Completing", name, "completed")
            }
            // These only look.
            SprintRequest::BeforeStart { .. } | SprintRequest::BeforeEnd { .. } => {
                return Vec::new();
            }
        };
        let unclear = format!("It's unclear whether {name} was {done}. Look at the board first.");
        self.ask_about_sprint(request, format!("{doing} {name}..."), Some(unclear))
    }

    pub(super) fn on_sprint_yes(&mut self, yes: Yes) -> Vec<Effect> {
        self.dialogs.pop_front();
        match yes {
            Yes::GoOn(report) => {
                let form = SprintBox::complete(*report, self.sprints());
                self.show_sprint(form);
                Vec::new()
            }
            Yes::Look(id) => self.on_sprint_step(SprintStep::Complete(id)),
            Yes::Start(request) => self.change_sprint(*request),
        }
    }

    pub(super) fn on_sprint_answer(&mut self, ask: u64, answer: SprintAnswer) {
        let at = self.sprints_asked.iter().position(|asked| asked.ask == ask);
        let Some(asked) = at.map(|at| self.sprints_asked.remove(at)) else {
            return;
        };
        let is_awaited = self
            .sprint_box()
            .is_some_and(|sprint| sprint.waits_for() == Some(ask));
        if is_awaited {
            self.on_awaited(answer);
            return;
        }
        // The user has closed the box, so only what became of a change matters.
        if asked.change.is_none() {
            return;
        }
        match answer {
            SprintAnswer::Done(text) => self.messages.inform(&text),
            SprintAnswer::Failed(why) => self.messages.fail(&why),
            SprintAnswer::End {
                note: Some(note), ..
            } => self.messages.fail(&note),
            _ => self.messages.inform(UNCHANGED),
        }
    }

    fn on_awaited(&mut self, answer: SprintAnswer) {
        match answer {
            SprintAnswer::Start { sprint, active } => {
                let today = self.time_zone.to_datetime(self.drawn_at.get()).date();
                let title = self.named(sprint.id, &sprint.name).start();
                let form = SprintBox::start(title, sprint, &active, today, &self.time_zone);
                self.show_sprint(form);
            }
            SprintAnswer::End { report, note } => {
                self.close_sprint_box();
                let name = self.named(report.sprint.id, &report.sprint.name);
                let text = words::report(&name, &report, note.as_deref());
                let yes = if report.blocking.is_empty() {
                    Yes::GoOn(Box::new(report))
                } else {
                    Yes::Look(report.sprint.id)
                };
                self.ask_sprint_question(&text, yes);
            }
            SprintAnswer::NeedsConfirmation { question, active } => {
                let sprint = self.sprint_box();
                let Some(SprintRequest::Start {
                    seen,
                    goal,
                    starts,
                    ends,
                    ..
                }) = sprint.and_then(SprintBox::stop_waiting)
                else {
                    return;
                };
                // The question of the engine has only names.
                let name = self.named(seen.id, &seen.name);
                let about = name.needs_id().then(|| words::about(&name));
                let text: Vec<String> = about.into_iter().chain([question]).collect();
                let request = SprintRequest::Start {
                    seen,
                    goal,
                    starts,
                    ends,
                    agreed: Some(active),
                };
                self.ask_sprint_question(&text, Yes::Start(Box::new(request)));
            }
            SprintAnswer::Done(text) => {
                self.close_sprint_box();
                self.messages.inform(&text);
            }
            SprintAnswer::Failed(why) => self.on_sprint_failed(&why),
        }
    }

    /// What is typed stays for another try. For the end of a sprint, the user
    /// needs to see first what is left in it.
    fn on_sprint_failed(&mut self, why: &str) {
        let Some(sprint) = self.sprint_box() else {
            return;
        };
        let request = sprint.stop_waiting();
        if let Some(SprintRequest::Complete { seen, .. }) = request {
            self.close_sprint_box();
            let text = [why.into(), String::new(), LOOK_AGAIN.into()];
            self.ask_sprint_question(&text, Yes::Look(seen.sprint.id));
        } else if !sprint.say_problem(why) {
            self.close_sprint_box();
            self.messages.fail(why);
        }
    }

    fn ask_sprint_question(&mut self, text: &[String], yes: Yes) {
        let question = Question::sprint(text, yes);
        self.dialogs.push_front(question.into());
    }

    /// Nobody will answer any more.
    pub(super) fn lose_sprint_answers(&mut self) {
        let asked = std::mem::take(&mut self.sprints_asked);
        for unclear in asked.into_iter().filter_map(|asked| asked.change) {
            self.messages.fail(&unclear);
        }
    }
}

/// What can be done with those that are active, or with the others.
fn steps(sprints: &[Sprint], is_active: bool) -> impl Iterator<Item = (String, Target)> {
    let listed = sprints.iter().filter(move |x| x.active == is_active);
    listed.map(|sprint| {
        let name = Named::new(sprint.id, &sprint.name, sprints);
        let (label, step) = if sprint.active {
            (name.complete(), SprintStep::Complete(sprint.id))
        } else {
            (name.start(), SprintStep::Start(sprint.id))
        };
        (label, Target::Sprint(step))
    })
}
