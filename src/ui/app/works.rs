//! What the user tells the works of agents that build stories by themselves.

use super::dialogs::Dialog;
use super::questions::{Answer, Question};
use super::start_agent::unclear_work;
use super::{App, Effect, Engine, Note};
use crate::domain::Snapshot;
use crate::domain::work::{HandOver, Hold, UserWish, WorkRequest, WorkView};
use crate::protocol::{ActionOutcome, ToEngine};
use crate::ui::Cmd;
use crate::ui::forms::answer;
use crate::ui::screens::start_agent::WayToWork;
use crate::ui::text::clean;

const OVER: &str = "This work is over.";
const WITH_USER: &str = "You have taken over. The agent waits until you hand it back.";
const WEAKENED: &str = "This is about weakened checks. Answer with {answer} what to do instead.";
const NO_QUESTION: &str = "The agent asks nothing here.";
const AT_WORK: &str = "The agent is at work. You can answer once it asks something.";
const NOT_BEGUN: &str = "The agent hasn't begun yet. You can answer once it asks something.";
/// The list has no room for all that an answer is about.
const OPEN_FIRST: &str = "Open it with Enter first. There is all that you answer to.";
const UNKNOWN_RESULT: &str =
    "The engine stopped before it answered about a work. Look at the work again.";

/// A wish that the engine hasn't answered yet.
pub(super) struct Asked {
    id: u64,
    request: WorkRequest,
    /// Where the story goes once it is handed over.
    way: Option<WayToWork>,
}

impl App {
    /// The work under the cursor, wherever the user is.
    fn work_at_cursor(&self) -> Option<(&WorkView, &Snapshot)> {
        let snapshot = self.snapshot.as_ref().filter(|_| !self.shows_no_item())?;
        let work = match &self.detail {
            Some(detail) => detail.work(snapshot),
            None => {
                let page = self.pages.get(self.open)?;
                let id = page.screen.work(snapshot)?;
                let mut works = snapshot.works.iter().flatten();
                works.find(|work| work.id == id)
            }
        };
        work.map(|work| (work, snapshot))
    }

    /// Whether the key is for the work under the cursor and for nothing else there.
    pub(super) fn is_for_work(&self, cmd: Cmd) -> bool {
        matches!(cmd, Cmd::Approve | Cmd::Answer | Cmd::Stop) && self.work_at_cursor().is_some()
    }

    /// What the key does with the work under the cursor, for a hint.
    pub(super) fn name_on_work(&self, cmd: Cmd) -> Option<&'static str> {
        let (work, _) = self.work_at_cursor()?;
        match cmd {
            Cmd::Approve => Some("Go on"),
            Cmd::Answer if work.hold.is_some() => Some("Answer"),
            Cmd::Answer => Some("Send back"),
            Cmd::Stop => Some("Drop"),
            _ => None,
        }
    }

    /// `None` if the command has nothing to do with a work here.
    pub(super) fn run_on_works(&mut self, cmd: Cmd) -> Option<Vec<Effect>> {
        if !self.is_for_work(cmd) {
            return None;
        }
        let is_list = self.detail.is_none();
        let (work, snapshot) = self.work_at_cursor()?;
        let refused = match cmd {
            Cmd::Approve => why_not_go(work),
            Cmd::Answer => why_not_told(work).or(is_list.then_some(OPEN_FIRST)),
            _ => work.phase.is_over().then_some(OVER),
        };
        if let Some(why) = refused {
            let offer = self.offer_in(why);
            let why = self.with_keys(why.into());
            self.messages.inform_with(&why, offer);
            return Some(Vec::new());
        }
        let tell = |what| WorkRequest::Tell {
            work: work.id,
            seen: work.since,
            what,
        };
        let question = match cmd {
            Cmd::Answer => {
                let form = answer::open(work, &clean(&snapshot.story_of_work(work)));
                return Some(self.show_form(form, None));
            }
            Cmd::Approve if work.hold == Some(Hold::Paused) => {
                let request = tell(UserWish::Go);
                return Some(self.ask_works(request));
            }
            Cmd::Approve => {
                let hold = work.hold.iter();
                let texts = hold.flat_map(|hold| [vec![hold.to_string()], hold.unsaid()].concat());
                let lines = texts.flat_map(|text| lines(&text));
                let lines = lines.chain([String::new(), "Go on?".into()]).collect();
                Question::new(lines, Answer::Tell(Box::new(tell(UserWish::Go))))
            }
            _ => {
                let story = clean(&snapshot.story_of_work(work));
                let lines = vec![
                    format!("Drop {story} in {}?", clean(&work.repo)),
                    "The agent stops for good. Its branch stays, and so does what is on GitHub."
                        .into(),
                ];
                Question::new(lines, Answer::Tell(Box::new(tell(UserWish::Drop))))
            }
        };
        self.dialogs.push_front(Dialog::Question(question));
        Some(Vec::new())
    }

    /// Without an engine nothing is sent, and the user hears why.
    pub(super) fn ask_works(&mut self, request: WorkRequest) -> Vec<Effect> {
        if self.engine != Engine::Connected {
            self.note = Some(Note::NoEngine);
            return Vec::new();
        }
        self.number_work(request).into_iter().collect()
    }

    /// Hands a story over. Returns the number of the wish, if it was sent.
    pub(super) fn ask_for_work(
        &mut self,
        order: HandOver,
        way: Option<WayToWork>,
    ) -> (Vec<Effect>, Option<u64>) {
        let effects = self.ask_works(WorkRequest::Start(order));
        let asked = self.works_asked.last_mut().filter(|_| !effects.is_empty());
        let id = asked.map(|asked| {
            asked.way = way;
            asked.id
        });
        (effects, id)
    }

    /// Gives a wish its number. A place counts only for the order that the user saw, so a
    /// second move waits until the first one is done.
    pub(super) fn number_work(&mut self, request: WorkRequest) -> Option<Effect> {
        let is_move = |request: &WorkRequest| matches!(request, WorkRequest::Move { .. });
        let mut asked = self.works_asked.iter();
        if is_move(&request) && asked.any(|asked| is_move(&asked.request)) {
            return None;
        }
        self.last_id += 1;
        let id = self.last_id;
        self.works_asked.push(Asked {
            id,
            request: request.clone(),
            way: None,
        });
        let request = Box::new(request);
        Some(Effect::Send(ToEngine::Work { id, request }))
    }

    /// The form waits until the engine has its text.
    pub(super) fn tell_from_form(&mut self, request: WorkRequest) -> Vec<Effect> {
        let effects = self.ask_works(request);
        let id = (!effects.is_empty()).then_some(self.last_id);
        if let Some(form) = self.form() {
            form.waits_for = id;
        }
        effects
    }

    pub(super) fn on_work_outcome(&mut self, id: u64, outcome: ActionOutcome) {
        let Some(index) = self.works_asked.iter().position(|asked| asked.id == id) else {
            return self.on_deed_outcome(id, outcome);
        };
        let Asked { request, way, .. } = self.works_asked.remove(index);
        if let WorkRequest::Start(order) = request {
            return self.on_handed_over(id, &order, way, outcome);
        }
        match outcome {
            ActionOutcome::Done(text) => {
                self.drop_form(id);
                if !text.is_empty() {
                    self.messages.inform(&text);
                }
            }
            ActionOutcome::Failed(text) | ActionOutcome::Busy(text) => {
                self.reopen_form(id);
                self.messages.fail(&text);
            }
            // The engine asks nothing about a work.
            _ => {
                self.reopen_form(id);
                self.messages.fail(UNKNOWN_RESULT);
            }
        }
    }

    pub(super) fn lose_works(&mut self) {
        for asked in std::mem::take(&mut self.works_asked) {
            match asked.request {
                WorkRequest::Start(order) => self.messages.fail(&unclear_work(&order.story)),
                _ => self.messages.fail(UNKNOWN_RESULT),
            }
        }
    }
}

fn lines(text: &str) -> Vec<String> {
    text.trim().lines().map(clean).collect()
}

fn why_not_go(work: &WorkView) -> Option<&'static str> {
    if work.can_go_on() {
        return None;
    }
    Some(match &work.hold {
        _ if work.phase.is_over() => OVER,
        Some(Hold::TakenOver) => WITH_USER,
        Some(Hold::Weakened(_)) => WEAKENED,
        _ => NO_QUESTION,
    })
}

fn why_not_told(work: &WorkView) -> Option<&'static str> {
    if work.can_be_told() {
        return None;
    }
    Some(match &work.hold {
        _ if work.phase.is_over() => OVER,
        Some(Hold::TakenOver) => WITH_USER,
        _ if work.waits_to_begin() => NOT_BEGUN,
        _ => AT_WORK,
    })
}
