//! The step that finds out whether the story is ready, before anybody plans it.
//!
//! An agent is only asked if nobody has judged this very text before: neither the user, nor
//! our own rules, nor an agent. It can't change anything, and only an answer without any
//! doubt lets the work go on without the user.

use std::time::Duration;

use async_trait::async_trait;
use jiff::Timestamp;
use serde_json::{Value, json};
use tokio::time::{sleep, timeout};
use tokio_util::sync::CancellationToken;

use super::carry_out::{Task, failed, run_notes};
use super::drive::Outcome;
use super::outside::{Book, Failure, Guide};
use super::shelf::Hub;
use super::words::{LOOK, Means, Words, in_dollars, limits_of, unread};
use crate::agent::{AgentEnd, Rights, StepJob, StepLimits};
use crate::clean::clean;
use crate::domain::work::{
    CHECK_SHARE, Conversation, Event, Hold, Need, Open, Spent, Step, StepEnd, StepRecord, Wish,
    WorkId, WorkPlace, Yield,
};
use crate::domain::{
    Fingerprint, LeftOut, Readiness, ReadyAnswer, ReadyBy, ReadyRecord, StoryDetails,
};
use crate::ready::{left_out, read_answer, ready_job, rules};
use crate::store::{SavedReady, SavedWork};

/// What the job of a story alone doesn't tell. Nothing of a story may ever get in here.
const IN_THE_FOLDER: &str = "\
The current folder is a copy of the repo that this story is for. Look at its code as far as you \
need it to decide. You can only read.
The agent that builds the story gets all that you find in `data`, but not `comments`. If it needs \
something that only a comment says, choose `unclear` and say in `reason` what has to be put into \
the description.";

/// Between two tries to read the comments. A short outage is no reason to ask the user.
const PAUSES: [Duration; 2] = [Duration::from_secs(10), Duration::from_secs(60)];

/// Who can tell whether a story is ready.
pub enum FirstLook {
    /// It is known already, and costs nothing. An error is the reason why neither we nor
    /// an agent can tell.
    Known(Fingerprint, Result<ReadyAnswer, String>),
    Ask(Box<Asked>),
}

/// What an agent is asked, and about which state of the story.
pub struct Asked {
    pub job: StepJob,
    pub story: Fingerprint,
    /// When it had changed for the last time.
    pub updated: Option<Timestamp>,
    pub left_out: Vec<LeftOut>,
    /// What was known about the story before.
    pub known: Option<ReadyRecord>,
}

/// Judges stories. Nothing of it changes a story.
#[async_trait]
pub trait Judge: Send + Sync {
    /// It can take minutes while a service doesn't answer, and ends at once if nobody waits
    /// for it any more.
    async fn check(&self, saved: &SavedWork, record: &StepRecord) -> Result<FirstLook, Failure>;

    /// What the agent has said, which is remembered for this state of the story. After a
    /// stop, it takes no time any more.
    async fn judged(
        &self,
        saved: &SavedWork,
        asked: &Asked,
        end: &AgentEnd,
        stop: &CancellationToken,
    ) -> Result<ReadyAnswer, Failure>;
}

/// Carries out the step. `unspent` is its end if no agent did anything.
pub(super) async fn look(
    task: &Task,
    place: &WorkPlace,
    conversation: Conversation,
    unspent: impl Fn(StepEnd) -> Outcome,
) -> Outcome {
    let outside = &task.hub.outside;
    let judge = &outside.script;
    let check = tokio::select! {
        biased;
        () = task.stop.cancelled() => return unspent(StepEnd::Stopped),
        check = judge.check(&task.saved, &task.record) => check,
    };
    let asked = match check {
        Ok(FirstLook::Known(story, answer)) => {
            let judged = answer.map_or_else(|why| Yield::NotJudged(clean(&why)), Yield::Judged);
            return Outcome {
                checked: Some(story),
                ..unspent(StepEnd::Done(judged))
            };
        }
        Ok(FirstLook::Ask(asked)) => asked,
        Err(failure) => return unspent(failed(failure)),
    };
    let agent_place = match outside.folders.agent_place(place).await {
        Ok(agent_place) => agent_place,
        Err(failure) => return unspent(failed(failure)),
    };
    let job = StepJob {
        // These two are never a matter of words.
        conversation,
        rights: Rights::Read,
        ..asked.job.clone()
    };
    let id = task.saved.work.id;
    let run = outside
        .runner
        .run(&id, &agent_place, job, task.stop.clone());
    let end = run.await;
    outside.folders.leave_place(&agent_place).await;
    let said = match &end.end {
        StepEnd::Done(_) => match judge.judged(&task.saved, &asked, &end, &task.stop).await {
            Ok(answer) => StepEnd::Done(Yield::Judged(answer)),
            Err(failure) => failed(failure),
        },
        StepEnd::Failed { .. } if task.stop.is_cancelled() => StepEnd::Stopped,
        // Another try would cost something again, and the story can go on without it.
        StepEnd::Failed { why, again: false } => StepEnd::Done(Yield::NotJudged(clean(why))),
        other => other.clone(),
    };
    let step = task.record.id;
    let event = Event::Ended {
        step,
        end: said,
        spent: end.spent_since(task.price),
    };
    Outcome {
        // No other step goes on with its conversation, so nobody has to know its price.
        run: Some(run_notes(step, &end)),
        checked: Some(asked.story),
        ..event.into()
    }
}

#[async_trait]
impl Judge for Words {
    async fn check(&self, saved: &SavedWork, record: &StepRecord) -> Result<FirstLook, Failure> {
        let Some(conversation) = record.before.conversation else {
            return Err(again("nobody knows its conversation"));
        };
        // Without a yes of the settings, nothing else is even read.
        self.sources.means(saved, record.step).await?;
        let mut pauses = PAUSES.into_iter();
        let (story, print, known) = loop {
            let story = self.sources.story(saved).await?;
            let print = Fingerprint::of_details(&story);
            let known = kept(&*self.book, saved).await?;
            match self.tell(saved, &story, &print, known.clone()).await {
                Some(answer) if answer.readiness != Readiness::Unknown => {
                    return Ok(FirstLook::Known(print, Ok(answer)));
                }
                Some(_) => match pauses.next() {
                    Some(pause) => sleep(pause).await,
                    None => return Ok(FirstLook::Known(print, Err(without_comments(&story)))),
                },
                None => break (story, print, known),
            }
        };

        let guide = self.folders.guide(&saved.work.place()).await?;
        let text = text_of(&guide);
        let mut job = ready_job(&story, text.as_deref());
        if let Some(parts) = job.data["left_out"].as_array_mut() {
            parts.extend(guide.left_out.into_iter().map(Into::into));
        }
        let shape = Some(job.shape.schema());
        // The story can take minutes. What the user has changed meanwhile counts.
        let means = self.sources.means(saved, record.step).await?;
        let limits = match share_of(&means, saved, limits_of(&means, saved)?) {
            Ok(limits) => limits,
            Err(why) => return Ok(FirstLook::Known(print, Err(why))),
        };
        Ok(FirstLook::Ask(Box::new(Asked {
            story: print,
            updated: story.updated,
            left_out: left_out(&story, text.as_deref()),
            known,
            job: StepJob {
                choice: means.choice,
                conversation,
                rights: Rights::Read,
                instructions: format!("{}\n\n{IN_THE_FOLDER}", job.instructions),
                data: job.data,
                shape,
                limits,
            },
        })))
    }

    async fn judged(
        &self,
        saved: &SavedWork,
        asked: &Asked,
        end: &AgentEnd,
        stop: &CancellationToken,
    ) -> Result<ReadyAnswer, Failure> {
        let answer = end.answer.as_ref();
        let answer = answer.ok_or_else(|| again("the agent gave no answer"))?;
        let answer = read_answer(answer).map_err(|_| again("the agent's answer can't be used"))?;
        if answer.readiness == Readiness::Unknown {
            return Err(again("the agent's answer can't be used"));
        }
        let print = asked.story.clone();
        let program = asked.job.choice.program.name().into();
        let left_out = asked.left_out.clone();
        let found =
            ReadyRecord::by_agent(print.clone(), program, answer, left_out, self.clock.now())
                .with_repo(&saved.work.repo)
                .with_updated(asked.updated);
        let answer = self.remember(saved, found, asked.known.as_ref()).await;
        let now = tokio::select! {
            biased;
            () = stop.cancelled() => None,
            story = timeout(LOOK, self.sources.story(saved)) => story.ok().and_then(Result::ok),
        };
        // If nobody can look now, whoever plans it reads the story anyway.
        if now.is_some_and(|story| has_changed(&story, &print)) {
            return Err(again("the story has changed while it was checked"));
        }
        Ok(answer)
    }
}

impl Words {
    /// What can be told without an agent. `Unknown` if the comments can't be read, since an
    /// answer may be among them.
    async fn tell(
        &self,
        saved: &SavedWork,
        story: &StoryDetails,
        print: &Fingerprint,
        before: Option<ReadyRecord>,
    ) -> Option<ReadyAnswer> {
        let is_known = |kept: &&ReadyRecord| {
            kept.is_for(&saved.work.repo) && kept.readiness(print) != Readiness::Unknown
        };
        let kept = before.as_ref().filter(is_known);
        if let Some(mine) = kept.filter(|kept| kept.by == ReadyBy::Me) {
            return Some(mine.answer.clone());
        }
        match rules(story) {
            Some(Readiness::Unknown) => Some(ReadyAnswer::default()),
            Some(readiness) => {
                let found = ReadyRecord::by_rules(print.clone(), readiness, self.clock.now())
                    .with_updated(story.updated);
                Some(self.remember(saved, found, before.as_ref()).await)
            }
            // A new version of our rules may see it in another way.
            None => kept
                .filter(|kept| kept.by != ReadyBy::Rules)
                .map(|kept| kept.answer.clone()),
        }
    }

    /// Saves it, so that nobody pays for the same answer twice. Returns the answer that
    /// counts: the user can have said something else meanwhile. `before` is what was known
    /// when the check began.
    async fn remember(
        &self,
        saved: &SavedWork,
        found: ReadyRecord,
        before: Option<&ReadyRecord>,
    ) -> ReadyAnswer {
        let answer = found.answer.clone();
        let Ok(kept) = kept(&*self.book, saved).await else {
            return answer;
        };
        let print = found.story.clone();
        // What came meanwhile can be about a newer text than this one.
        let is_newer = |kept: &ReadyRecord| !kept.is_about(&print) && Some(kept) != before;
        if kept.as_ref().is_some_and(is_newer) {
            return answer;
        }
        let Some(record) = found.or_kept(kept, &print) else {
            return answer;
        };
        let answer = record.answer.clone();
        save(&*self.book, saved, record).await;
        answer
    }
}

/// What the user goes on with, although the story isn't ready.
pub(super) struct Anyway {
    saved: SavedWork,
    answer: ReadyAnswer,
}

impl Anyway {
    pub(super) fn of(hub: &Hub, id: WorkId, wish: &Wish) -> Option<Self> {
        let is_go = matches!(wish, Wish::Go | Wish::GoAs { .. });
        let mut states = hub.states().into_iter().filter(|_| is_go);
        let saved = states.find(|state| state.saved.work.id == id)?.saved;
        let Some(Hold::Needs(Need::NotReady(answer))) = saved.work.hold.clone() else {
            return None;
        };
        Some(Self { saved, answer })
    }

    /// From now on, this state of the story counts as ready, so nobody asks about it again.
    /// If that can't be saved, there is one question more another time.
    pub(super) async fn remember(self, hub: &Hub) {
        let book = &*hub.outside.book;
        let Ok(Some(asked)) = kept(book, &self.saved).await else {
            return;
        };
        if asked.answer == self.answer {
            let now = hub.outside.clock.now();
            let mine = ReadyRecord::by_me(asked.story, Readiness::Ready, now);
            save(book, &self.saved, mine.with_updated(asked.updated)).await;
        }
    }
}

/// What is known about the story of this work. Another site can have a story with the same
/// key, so without its site nothing is known.
async fn kept(book: &dyn Book, saved: &SavedWork) -> Result<Option<ReadyRecord>, Failure> {
    let Some(account) = &saved.beside.account else {
        return Ok(None);
    };
    let record = book.ready(account.site.clone(), saved.work.story.clone());
    record.await.map_err(|error| unread(&error))
}

async fn save(book: &dyn Book, saved: &SavedWork, record: ReadyRecord) {
    let Some(account) = &saved.beside.account else {
        return;
    };
    let ready = SavedReady {
        site: account.site.clone(),
        story: saved.work.story.clone(),
        record,
    };
    if book.save_ready(ready).await.is_err() {
        tracing::warn!("whether a story is ready could not be saved");
    }
}

/// Whether somebody has changed the story since this state of it. Without its comments, only
/// the rest of it can tell.
fn has_changed(story: &StoryDetails, since: &Fingerprint) -> bool {
    let now = Fingerprint::of_details(story);
    if story.comments_problem.is_some() {
        !now.has_same_text(since)
    } else {
        now != *since
    }
}

/// Of these limits for any step, what is left for this check with all its tries. An error is
/// the reason why it can't go on.
fn share_of(means: &Means, saved: &SavedWork, limits: StepLimits) -> Result<StepLimits, String> {
    let (rules, spent) = (&means.rules, &saved.work.spent);
    let check = saved.beside.check.as_ref();
    let before = check.and_then(|check| check.before).unwrap_or(*spent);
    let left = |limit: u64, now: u64, before: u64, what: &str| {
        let used = now.saturating_sub(before);
        let left = (limit / CHECK_SHARE).saturating_sub(used);
        // An agent could take a zero for no limit.
        let why =
            || format!("a check may use a quarter of the story's {what}, and that is used up");
        (left > 0).then_some(left).ok_or_else(why)
    };
    let seconds = left(rules.seconds, spent.seconds, before.seconds, "time")?;
    let cost = |spent: &Spent| spent.micro_dollars.unwrap_or(0);
    let money = left(rules.micro_dollars, cost(spent), cost(&before), "money")?;
    let time = limits.time.min(Duration::from_secs(seconds));
    let dollars = in_dollars(money);
    Ok(StepLimits {
        time,
        quiet: limits.quiet.min(time),
        dollars: Some(limits.dollars.map_or(dollars, |all| all.min(dollars))),
        ..limits
    })
}

/// The files one after the other, each below its name.
fn text_of(guide: &Guide) -> Option<String> {
    let files = guide.files.iter();
    let texts: Vec<_> = files
        .map(|(file, text)| format!("{file}:\n\n{text}"))
        .collect();
    (!texts.is_empty()).then(|| texts.join("\n\n"))
}

fn without_comments(story: &StoryDetails) -> String {
    let problem = story.comments_problem.as_deref().unwrap_or_default();
    let problem = problem.trim_end_matches('.');
    format!("its comments can't be read: {problem}")
}

/// Why the story didn't seem ready, for those who have not seen the check. They need it as
/// long as they are told what the user answered. If there was no answer, only the plan has
/// to know that nobody will give one.
pub(super) fn doubts(saved: &SavedWork, record: &StepRecord) -> Option<Value> {
    let word = saved.beside.check.as_ref()?.word.as_ref()?;
    let Need::NotReady(asked) = &word.question else {
        return None;
    };
    let answer = match word.answer {
        Some(order) => {
            let mut told = record.before.told.iter();
            let text = told.find_map(|open| match open {
                Open::Wish { id, text } if *id == order => Some(text.clone()),
                _ => None,
            });
            Some(text?)
        }
        None if record.step == Step::Plan => None,
        None => return None,
    };
    let (found, reason) = match &asked.readiness {
        Readiness::Unclear(why) => ("unclear", why),
        Readiness::TooBig(why) => ("too big", why),
        Readiness::Ready | Readiness::Unknown => return None,
    };
    Some(json!({
        "found": found,
        "reason": reason,
        "questions": asked.questions,
        "answer": answer,
    }))
}

/// Another try can help.
fn again(why: &str) -> Failure {
    let why = why.into();
    Failure { why, again: true }
}
