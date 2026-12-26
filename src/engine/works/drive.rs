//! Drives one work: an event, what follows from it, the save, and only then the
//! deed.

use std::collections::VecDeque;
use std::future::{Future, pending};
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use jiff::Timestamp;
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::sync::oneshot;
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::carry_out::{Task, carry_out};
use super::entries::{accepted, agreed, learned, lines, with_login, with_word};
use super::look_up::look_up;
use super::outside::Page;
use super::shelf::Hub;
use crate::agent::PriceBefore;
use crate::domain::Fingerprint;
use crate::domain::weakened::SeenChange;
use crate::domain::work::{
    Event, FACTS_EVERY, Hold, Next, Order, Phase, RunNotes, Spent, Step, StepRecord, Work, WorkId,
    after_restart, inspect_anew, next,
};
use crate::store::{
    Beside, Note, NoteKind, SavedWork, SentDeed, StoreError, StoryCheck, ToldStory,
};

/// How long a deed waits for the time of GitHub. Without it, one whose answer
/// gets lost can be harder to find.
const TIME_LIMIT: Duration = Duration::from_secs(10);

pub(super) const NOTHING_CHANGED: &str = "That isn't possible at this point, so nothing was changed. \
     Look at the work again.";
/// After a mistake of ours.
pub(super) const MISTAKE: &str = "Something went wrong with this work. Restart cruisectl to go on.";

/// Something for a work. The sender hears whether it was saved, and gets an error
/// too if it changed nothing.
pub(super) struct Mail {
    pub event: Event,
    pub done: Option<oneshot::Sender<Result<(), String>>>,
    pub said: Said,
}

/// What the user says besides a wish. It is saved together with it.
pub(super) enum Said {
    Nothing,
    /// Why weakened checks are fine.
    Reason(String),
    /// About a finding.
    Decision(Note),
}

/// What came of an order.
pub(super) struct Outcome {
    pub event: Event,
    /// What the conversation has cost by now.
    pub price: Option<(Uuid, PriceBefore)>,
    pub run: Option<RunNotes>,
    /// The story that the agent was told.
    pub story: Option<ToldStory>,
    /// What an inspection has found.
    pub weakened: Option<Vec<SeenChange>>,
    /// The story as it was looked at to find out whether it is ready.
    pub checked: Option<Fingerprint>,
    pub notes: Vec<(NoteKind, Note)>,
}

impl From<Event> for Outcome {
    fn from(event: Event) -> Self {
        Self {
            event,
            price: None,
            run: None,
            story: None,
            weakened: None,
            checked: None,
            notes: Vec::new(),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Doing {
    Step(Uuid),
    Look(Uuid),
    Facts,
}

struct Running {
    what: Doing,
    stop: CancellationToken,
    end: Pin<Box<dyn Future<Output = Outcome> + Send>>,
}

enum News {
    /// The engine has just started.
    Restart,
    Outcome(Box<Outcome>),
    Mail(Box<Mail>),
}

impl News {
    /// What happened outside, so that nobody will tell it again.
    fn has_to_stay(&self) -> bool {
        let Self::Outcome(outcome) = self else {
            return matches!(self, Self::Restart);
        };
        matches!(outcome.event, Event::Ended { .. } | Event::Found { .. })
    }
}

pub(super) struct Driver {
    hub: Arc<Hub>,
    saved: SavedWork,
    mail: UnboundedReceiver<Mail>,
    /// What happened and couldn't be saved yet, the oldest first.
    news: VecDeque<News>,
    /// The newest order that nobody has begun with.
    order: Option<Order>,
    /// What the conversation of the ordered step had cost before it.
    price: PriceBefore,
    running: Option<Running>,
    looked_at_github: Option<Timestamp>,
    /// The first look after a start waits for its turn.
    is_restart: bool,
    is_closing: bool,
}

impl Driver {
    pub fn new(hub: Arc<Hub>, saved: SavedWork, mail: UnboundedReceiver<Mail>) -> Self {
        Self {
            hub,
            saved,
            mail,
            news: VecDeque::new(),
            order: None,
            price: PriceBefore::Unknown,
            running: None,
            looked_at_github: None,
            is_restart: false,
            is_closing: false,
        }
    }

    /// For a work that an earlier engine has left.
    pub fn after_restart(self) -> Self {
        Self {
            news: VecDeque::from([News::Restart]),
            is_restart: true,
            ..self
        }
    }

    pub async fn drive(mut self) {
        let _watch = Watch(self.hub.clone(), self.id());
        self.work_off().await;
        loop {
            self.begin();
            if self.is_closing && self.running.is_none() {
                return;
            }
            let closing = self.hub.closing.clone();
            tokio::select! {
                biased;
                () = closing.cancelled(), if !self.is_closing => self.close(),
                outcome = end_of(&mut self.running) => {
                    self.running = None;
                    self.news.push_back(News::Outcome(Box::new(outcome)));
                }
                mail = self.mail.recv(), if !self.is_closing => match mail {
                    Some(mail) => self.news.push_back(News::Mail(Box::new(mail))),
                    None => return,
                },
            }
            self.work_off().await;
        }
    }

    fn id(&self) -> WorkId {
        self.saved.work.id
    }

    /// Lets a step come to its end. All else only looks, and is done again later.
    fn close(&mut self) {
        self.is_closing = true;
        match &self.running {
            Some(Running {
                what: Doing::Step(_),
                stop,
                ..
            }) => stop.cancel(),
            _ => self.running = None,
        }
    }

    /// Takes in the news one by one. If one can't be saved, those behind it wait,
    /// since they may only be true after it.
    async fn work_off(&mut self) {
        while let Some(news) = self.news.pop_front() {
            let is_new = match self.take(&news).await {
                Ok(is_new) => is_new,
                Err(error) => {
                    tracing::warn!("a work could not be saved, so it waits");
                    let trouble = trouble(&error);
                    self.news.push_front(news);
                    self.give_up(&trouble);
                    self.hub.set_trouble(self.id(), Some(trouble));
                    return;
                }
            };
            if let News::Mail(mail) = news {
                let nothing = || Err(NOTHING_CHANGED.into());
                answer(*mail, if is_new { Ok(()) } else { nothing() });
            }
        }
        self.hub.set_trouble(self.id(), None);
    }

    /// Keeps only what nobody will tell again.
    fn give_up(&mut self, trouble: &str) {
        let (kept, others) = std::mem::take(&mut self.news)
            .into_iter()
            .partition(News::has_to_stay);
        self.news = kept;
        for news in others {
            if let News::Mail(mail) = news {
                answer(*mail, Err(trouble.into()));
            }
        }
    }

    /// Finds out what follows from the news, and saves it. Only then it counts.
    /// Returns whether anything follows.
    async fn take(&mut self, news: &News) -> Result<bool, StoreError> {
        let now = self.hub.outside.clock.now();
        let before = &self.saved;
        let rules = self.hub.rules_of(&before.work.repo);
        let (event, outcome) = match news {
            News::Restart => (None, None),
            News::Mail(mail) => (Some(&mail.event), None),
            News::Outcome(outcome) => (Some(&outcome.event), Some(&**outcome)),
        };
        let Next { work, order } = match event {
            Some(event) => next(&before.work, event, &rules, now),
            None => {
                let is_lost = matches!(&before.work.hold,
                    Some(Hold::Weakened(checks)) if !before.beside.knows(checks));
                // Nobody can judge what isn't shown.
                let anew = is_lost.then(|| inspect_anew(&before.work, &rules, now));
                anew.flatten()
                    .unwrap_or_else(|| after_restart(&before.work))
            }
        };
        let order = order.or_else(|| self.look_at_github(&work, event, now));
        if order == Some(Order::Stop) {
            // It ends even if this can't be saved: that does no harm.
            self.stop_step();
        }
        let beside = learned(&before.beside, outcome);
        let beside = with_login(beside, &before.work, event);
        let mut beside = with_word(beside, &before.work, event, &work, now);
        let mut price = self.price;
        let mut work = work;
        if let Some(Order::Do(record)) = &order {
            if self.is_closing {
                // The next start finds that nothing was done, and that is no
                // failed try.
                work.step = work.step.map(stopped);
            }
            price = prepare(&self.hub, &mut beside, record, work.spent).await;
        }
        let notes = match news {
            News::Outcome(outcome) => outcome.notes.clone(),
            News::Mail(mail) => match &mail.said {
                // Nobody will read it any more.
                Said::Decision(_) if before.work.phase.is_over() => Vec::new(),
                Said::Decision(note) => vec![(NoteKind::Finding, note.clone())],
                _ => agreed(&before.work, mail, now).map_or_else(Vec::new, |yes| {
                    let (checks, agreed) = yes;
                    beside.agree(&checks, &agreed);
                    accepted(&checks, &agreed)
                }),
            },
            News::Restart => Vec::new(),
        };
        let saved = SavedWork { work, beside };
        let lines = lines(&before.work, event, &saved.work, now);
        let has_changed = saved != *before || !lines.is_empty() || !notes.is_empty();
        let is_new = has_changed || order.is_some();
        if has_changed {
            let page = Page {
                saved: saved.clone(),
                lines,
                notes,
            };
            self.hub.outside.book.save(page).await?;
            self.saved = saved;
        }
        self.price = price;
        if matches!(event, Some(Event::Facts(_))) {
            self.looked_at_github = Some(now);
        }
        let is_decision =
            matches!(news, News::Mail(mail) if matches!(mail.said, Said::Decision(_)));
        if is_decision
            && self
                .running
                .as_ref()
                .is_some_and(|it| it.what == Doing::Facts)
        {
            // They can be from before the decision, and would ask for it once more.
            self.running = None;
        }
        self.accept(order);
        self.hub.publish(&self.saved, self.is_busy());
        Ok(is_new)
    }

    /// Works that wait for people have to hear from GitHub too, and only a look
    /// can tell that a pull request was merged.
    fn look_at_github(&self, work: &Work, event: Option<&Event>, now: Timestamp) -> Option<Order> {
        let is_due = self.looked_at_github.is_none_or(|last| {
            let gap = now.duration_since(last);
            gap >= FACTS_EVERY || gap.is_negative()
        });
        let is_open = matches!(work.phase, Phase::Checking | Phase::Clean | Phase::WithTeam);
        let is_free = work.step.is_none() && work.hold != Some(Hold::TakenOver);
        let is_wanted = event == Some(&Event::Time) && is_due && is_open && is_free;
        (is_wanted && work.pr.is_some()).then_some(Order::ReadFacts)
    }

    /// Whether something of a step runs, or is about to.
    fn is_busy(&self) -> bool {
        let doing = self.running.as_ref().map(|running| running.what);
        matches!(doing, Some(Doing::Step(_) | Doing::Look(_)))
            || matches!(self.order, Some(Order::Do(_) | Order::LookUp(_)))
    }

    fn stop_step(&self) {
        if let Some(Running {
            what: Doing::Step(_),
            stop,
            ..
        }) = &self.running
        {
            stop.cancel();
        }
    }

    /// The newest order counts.
    fn accept(&mut self, order: Option<Order>) {
        let doing = self.running.as_ref().map(|running| running.what);
        match (order, doing) {
            // Facts that are read anew every minute would never come if GitHub is
            // slow.
            (None, _) | (Some(Order::ReadFacts), Some(Doing::Facts)) => {}
            // Its end answers.
            (Some(Order::Stop), Some(Doing::Step(_) | Doing::Look(_))) => self.order = None,
            // Nothing runs that could be stopped, but it has to be known what the
            // step did.
            (Some(Order::Stop), _) => {
                self.running = None;
                self.order = self.saved.work.step.clone().map(Order::LookUp);
            }
            (Some(Order::LookUp(record)), Some(Doing::Look(id))) if record.id == id => {}
            (Some(order), doing) => {
                if doing == Some(Doing::Facts) {
                    // They would be from before this step.
                    self.running = None;
                }
                self.order = Some(order);
            }
        }
    }

    /// Begins with the order if nothing else runs, and if it still fits.
    fn begin(&mut self) {
        if self.running.is_some() || self.is_closing {
            return;
        }
        let open = self.saved.work.step.as_ref().map(|record| record.id);
        let (hub, saved) = (self.hub.clone(), self.saved.clone());
        let stop = CancellationToken::new();
        let (what, end): (_, Pin<Box<dyn Future<Output = Outcome> + Send>>) =
            match self.order.take() {
                Some(Order::Do(record)) if open == Some(record.id) => {
                    let what = Doing::Step(record.id);
                    let task = Task {
                        hub,
                        saved,
                        record,
                        price: self.price,
                        stop: stop.clone(),
                    };
                    (what, Box::pin(carry_out(task)))
                }
                Some(Order::LookUp(record)) if open == Some(record.id) => {
                    let what = Doing::Look(record.id);
                    let is_restart = std::mem::take(&mut self.is_restart);
                    (what, Box::pin(look(hub, saved, record, is_restart)))
                }
                Some(Order::ReadFacts) if open.is_none() => {
                    (Doing::Facts, Box::pin(read_facts(hub, saved)))
                }
                _ => {
                    self.hub.set_busy(self.id(), false);
                    return;
                }
            };
        self.running = Some(Running { what, stop, end });
        self.hub.set_busy(self.id(), self.is_busy());
    }
}

/// Notes what a step needs to be found or counted later. Returns what its
/// conversation had cost before.
async fn prepare(hub: &Hub, beside: &mut Beside, record: &StepRecord, spent: Spent) -> PriceBefore {
    if record.step.needs_agent() {
        let Some(conversation) = record.before.conversation else {
            return PriceBefore::Unknown;
        };
        if record.step == Step::Readiness {
            // Another try of the same check goes on with what the first one had.
            let before = beside.check.take().and_then(|check| check.before);
            beside.check = Some(StoryCheck {
                before: before.or(Some(spent)),
                ..StoryCheck::default()
            });
        }
        let price = beside.price_before(&conversation);
        beside.set_price(conversation.id, PriceBefore::Unknown);
        return price;
    }
    if record.step == Step::AskCopilot {
        // Only the time tells this request from others.
        let time = timeout(TIME_LIMIT, hub.outside.hands.now()).await;
        beside.sent = Some(SentDeed {
            step: record.step,
            head: record.before.head.clone(),
            since: time.ok().flatten(),
        });
    }
    PriceBefore::Unknown
}

/// Tells the user if a mistake of ours ends the work, or it would look as if it
/// still went on.
struct Watch(Arc<Hub>, WorkId);

impl Drop for Watch {
    fn drop(&mut self) {
        if std::thread::panicking() {
            self.0.set_busy(self.1, false);
            self.0.set_trouble(self.1, Some(MISTAKE.into()));
        }
    }
}

async fn end_of(running: &mut Option<Running>) -> Outcome {
    match running {
        Some(running) => running.end.as_mut().await,
        None => pending().await,
    }
}

async fn look(hub: Arc<Hub>, saved: SavedWork, record: StepRecord, is_restart: bool) -> Outcome {
    // After a start, not all of them at once.
    let _turn = if is_restart {
        hub.looks.acquire().await.ok()
    } else {
        None
    };
    let found = look_up(&hub, &saved, &record).await;
    let step = record.id;
    Event::Found {
        step,
        found,
        spent: None,
    }
    .into()
}

async fn read_facts(hub: Arc<Hub>, saved: SavedWork) -> Outcome {
    let outside = &hub.outside;
    let facts = outside.script.facts(&*outside.github, &saved).await;
    Event::Facts(Box::new(facts)).into()
}

fn answer(mail: Mail, result: Result<(), String>) {
    if let Some(done) = mail.done {
        // Whoever asked may be gone.
        let _ = done.send(result);
    }
}

pub(super) fn trouble(error: &StoreError) -> String {
    format!("This could not be saved, so nothing more is done for now. {error}")
}

fn stopped(record: StepRecord) -> StepRecord {
    StepRecord {
        is_stopped: true,
        ..record
    }
}
