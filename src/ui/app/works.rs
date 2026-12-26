//! What the user tells the works of agents that build stories by themselves.

use super::dialogs::Dialog;
use super::questions::{Answer, Question};
use super::shown::Shown;
use super::start_agent::unclear_work;
use super::{App, Effect, Engine, Note};
use crate::domain::work::{
    HandOver, Hold, Need, Phase, Step, UserWish, WorkPage, WorkRequest, WorkView,
};
use crate::domain::{Person, Snapshot};
use crate::protocol::{ActionOutcome, ToEngine};
use crate::ui::command::{Cmd, ScreenId};
use crate::ui::forms::answer;
use crate::ui::screens::queue::UNKNOWN;
use crate::ui::screens::start_agent::WayToWork;
use crate::ui::screens::words::POINT;
use crate::ui::text::clean;

const OVER: &str = "This work is over.";
const WITH_USER: &str = "You have taken over. The agent waits until you hand it back.";
const WEAKENED: &str = "This is about weakened checks. Answer with {answer} what to do instead.";
const MAY_BE_HERE: &str = "Commits that were never pushed may be only here.";
const NOBODY_TELLS: &str = "Nothing here tells you of it afterwards.";
const DISPUTED: &str = "The agents can't settle these findings. Answer with {answer} what to do.";
const CUT_SHORT: &str = "The step that runs is cut short. What it has changed so far stays in the \
    work folder.";
const NO_QUESTION: &str = "The agent asks nothing here.";
const NOTHING_HERE: &str = "Nothing is here that you could answer.";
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
            Cmd::Stop if work.phase.is_over() => Some("Forget"),
            Cmd::Stop => Some("Drop"),
            _ => None,
        }
    }

    /// `None` if the command has nothing to do with a work here.
    pub(super) fn run_on_works(&mut self, cmd: Cmd) -> Option<Vec<Effect>> {
        if let Some(why) = self.why_no_work(cmd) {
            self.messages.inform(why);
            return Some(Vec::new());
        }
        if !self.is_for_work(cmd) {
            return None;
        }
        let is_list = self.detail.is_none();
        let (work, snapshot) = self.work_at_cursor()?;
        let refused = match cmd {
            Cmd::Approve if work.hold == Some(Hold::Paused) => why_not_go(work),
            Cmd::Approve => why_not_go(work).or(is_list.then(|| OPEN_FIRST.into())),
            Cmd::Answer => why_not_told(work).or(is_list.then(|| OPEN_FIRST.into())),
            _ => None,
        };
        if let Some(why) = refused {
            let offer = self.offer_in(&why);
            let why = self.with_keys(why);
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
                let (lines, wish) = ask_to_go_on(work, snapshot.github_me.as_ref());
                Question::new(lines, Answer::Tell(Box::new(tell(wish))))
            }
            _ => {
                let story = clean(&snapshot.story_of_work(work));
                let detail = self.detail.as_ref();
                let page = detail.and_then(|detail| detail.looks().work(work.id));
                let (lines, wish) = if work.phase.is_over() {
                    (what_is_forgotten(work, &story, page), UserWish::Forget)
                } else {
                    let question = format!("Drop {story} in {}?", clean(&work.repo));
                    let lines = [question].into_iter().chain(what_stays(work, page));
                    (lines.collect(), UserWish::Drop)
                };
                Question::new(lines, Answer::Tell(Box::new(tell(wish))))
            }
        };
        self.dialogs.push_front(Dialog::Question(question));
        Some(Vec::new())
    }

    /// What to say to a key for a work in the list of works, if there is none.
    fn why_no_work(&self, cmd: Cmd) -> Option<&'static str> {
        let is_for_one = matches!(cmd, Cmd::Approve | Cmd::Answer | Cmd::Stop);
        let page = self.pages.get(self.open)?;
        let is_list = self.detail.is_none() && page.id == ScreenId::Queue;
        if !is_for_one || !is_list || self.shows_no_item() || self.work_at_cursor().is_some() {
            return None;
        }
        let works = self.snapshot.as_ref()?.works.as_ref();
        Some(works.map_or(UNKNOWN, |_| NOTHING_HERE))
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
                self.refuse_form(id);
                self.messages.fail(&text);
            }
            // The engine asks nothing about a work.
            _ => {
                self.reopen_form(id);
                self.messages.fail(UNKNOWN_RESULT);
            }
        }
    }

    /// Its text was not taken. If that is because the work asks something else by now, the
    /// form has to show that, or the text could never be sent.
    fn refuse_form(&mut self, id: u64) {
        for form in self.all_forms().filter(|form| form.waits_for == Some(id)) {
            form.form.on_refusal();
        }
        self.reopen_form(id);
        self.follow_works();
    }

    /// Tells the open forms how the works are now.
    pub(super) fn follow_works(&mut self) {
        let works = self.snapshot.as_ref().and_then(|s| s.works.clone());
        let Some(works) = works else {
            return;
        };
        for form in self.all_forms() {
            if form.form.on_works(&works) {
                form.shown = Shown::default();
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

/// What the user reads before the work goes on, and what their yes means. A work acts for
/// one login on GitHub, so it needs a yes to another one.
fn ask_to_go_on(work: &WorkView, me: Option<&Person>) -> (Vec<String>, UserWish) {
    let mut lines = answer::question(work);
    lines.push(String::new());
    let is_other = |me: &&Person| work.takes_other_login() && work.me.as_ref() != Some(&me.id);
    let Some(me) = me.filter(is_other) else {
        lines.push("Go on?".into());
        return (lines, UserWish::Go);
    };
    let name = clean(&me.name);
    let before = match work.me {
        Some(_) => "So far, it has acted for another login on GitHub.",
        None => "It isn't known for which login it has acted on GitHub.",
    };
    lines.push(format!("{before} From now on, it acts as {name}."));
    lines.push(format!("Go on as {name}?"));
    (lines, UserWish::GoAs(me.id.clone()))
}

/// What happens to all that there is of a work if it is dropped.
fn what_stays(work: &WorkView, page: Option<&WorkPage>) -> Vec<String> {
    if work.phase == Phase::Queued {
        return vec!["It hasn't begun yet.".into()];
    }
    let mut lines =
        vec!["The agent stops for good. Its branch stays, and so does what is on GitHub.".into()];
    if work.step.is_some_and(Step::changes_files) {
        lines.push(CUT_SHORT.into());
    }
    lines.extend(what_is_left(work));
    lines.push(where_it_was(page));
    lines
}

/// The question whether to forget a work. Without it, nobody tells the user what it has
/// left behind.
fn what_is_forgotten(work: &WorkView, story: &str, page: Option<&WorkPage>) -> Vec<String> {
    let mut lines = vec![
        format!("Forget the work on {story} in {}?", clean(&work.repo)),
        "cruisectl deletes what it knows about it. Its branch and what is on GitHub stay.".into(),
        format!("The branch is {}.", clean(&work.branch)),
        where_it_was(page),
    ];
    if let Some(left) = &work.left {
        lines.extend(what_is_left(work));
        if left.is_incomplete {
            lines.push(MAY_BE_HERE.into());
        }
        lines.push(NOBODY_TELLS.into());
    }
    lines
}

/// What GitHub doesn't have.
fn what_is_left(work: &WorkView) -> Vec<String> {
    let Some(left) = &work.left else {
        return Vec::new();
    };
    let details = left.details().into_iter();
    let details = details.map(|text| format!("{POINT}{}", clean(&text)));
    [clean(&left.to_string())]
        .into_iter()
        .chain(details)
        .chain(answer::marked(&left.unsaid()))
        .collect()
}

fn where_it_was(page: Option<&WorkPage>) -> String {
    match page {
        Some(page) if page.folder.is_none() && !page.is_folder_unread => {
            "It has no work folder.".into()
        }
        page => match page.and_then(|page| page.folder.as_ref()) {
            Some(folder) => format!("The work folder stays: {}", clean(folder)),
            None => "The work folder stays.".into(),
        },
    }
}

/// Why it does nothing, if that is the reason for a refusal.
fn or_trouble(work: &WorkView, why: &str) -> String {
    let trouble = work.trouble.as_deref().filter(|_| !work.phase.is_over());
    trouble.map_or(why.into(), clean)
}

fn why_not_go(work: &WorkView) -> Option<String> {
    if work.can_go_on() {
        return None;
    }
    let why = match &work.hold {
        _ if work.phase.is_over() => OVER,
        Some(Hold::TakenOver) => WITH_USER,
        Some(Hold::Weakened(_)) => WEAKENED,
        Some(Hold::Needs(Need::Disputed(_))) => DISPUTED,
        _ => NO_QUESTION,
    };
    Some(or_trouble(work, why))
}

fn why_not_told(work: &WorkView) -> Option<String> {
    if work.can_be_told() {
        return None;
    }
    let why = match &work.hold {
        _ if work.phase.is_over() => OVER,
        Some(Hold::TakenOver) => WITH_USER,
        _ if work.waits_to_begin() => NOT_BEGUN,
        _ => AT_WORK,
    };
    Some(or_trouble(work, why))
}
