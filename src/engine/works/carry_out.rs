//! Does one step for real, once.

use std::sync::Arc;

use tokio::time::Instant;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::deeds::{Answered, ask, made};
use super::drive::Outcome;
use super::outside::{Assignment, Cut, Failure, Reading};
use super::shelf::Hub;
use super::test_run;
use crate::agent::{AgentEnd, PriceBefore, Rights};
use crate::clean::clean;
use crate::domain::Sha;
use crate::domain::work::RunNotes;
use crate::domain::work::{
    Conversation, Event, Found, Spent, Step, StepEnd, StepRecord, WeakId, WorkPlace, Yield,
};
use crate::store::{Note, NoteKind, SavedWork, ToldStory};

pub(super) struct Task {
    pub hub: Arc<Hub>,
    pub saved: SavedWork,
    pub record: StepRecord,
    /// What the conversation had cost before this step.
    pub price: PriceBefore,
    pub stop: CancellationToken,
}

type Notes = Vec<(NoteKind, Note)>;

/// What a step without an agent gives besides its end. It is saved together with it.
#[derive(Default)]
struct Extra {
    notes: Notes,
    story: Option<ToldStory>,
}

/// How a step ended, or that nobody can tell.
enum Ending {
    Is(StepEnd),
    Unclear,
}

impl From<Result<Yield, Failure>> for Ending {
    fn from(result: Result<Yield, Failure>) -> Self {
        Self::Is(match result {
            Ok(result) => StepEnd::Done(result),
            Err(failure) => failed(failure),
        })
    }
}

/// The reason can have words of Git, GitHub or a repo in it, and the user sees it.
fn failed(Failure { why, again }: Failure) -> StepEnd {
    let why = clean(&why);
    StepEnd::Failed { why, again }
}

pub(super) async fn carry_out(task: Task) -> Outcome {
    // This clock stands still while the computer sleeps.
    let began = Instant::now();
    if task.record.step.needs_agent() {
        return let_agent(&task).await;
    }
    let mut extra = Extra::default();
    let ending = task.on_this_computer_or_github(&mut extra).await;
    let spent = Spent {
        seconds: began.elapsed().as_secs(),
        ..Spent::default()
    };
    let step = task.record.id;
    let event = match ending {
        // What was stopped has not failed.
        Ending::Is(StepEnd::Failed { .. }) if task.stop.is_cancelled() => Event::Ended {
            step,
            end: StepEnd::Stopped,
            spent,
        },
        Ending::Is(end) => Event::Ended { step, end, spent },
        Ending::Unclear => Event::Found {
            step,
            found: Found::Unclear,
            spent: Some(spent),
        },
    };
    Outcome {
        notes: extra.notes,
        story: extra.story,
        ..event.into()
    }
}

impl Task {
    fn place(&self) -> WorkPlace {
        self.saved.work.place()
    }

    async fn on_this_computer_or_github(&self, extra: &mut Extra) -> Ending {
        let on_github = matches!(
            self.record.step,
            Step::Open | Step::AskCopilot | Step::Describe | Step::Rerun { .. }
        );
        if on_github {
            return self.on_github().await;
        }
        let place = self.place();
        let _folder = tokio::select! {
            biased;
            () = self.stop.cancelled() => return Ending::Is(StepEnd::Stopped),
            folder = self.hub.folder(&place) => folder,
        };
        match self.in_folder(&place, extra).await {
            Ok(Cut::Done(result)) => Ending::Is(StepEnd::Done(result)),
            Ok(Cut::Stopped) => Ending::Is(StepEnd::Stopped),
            Err(failure) => Ending::Is(failed(failure)),
        }
    }

    /// The newest commit that the work knows. Before the first one, that is the start
    /// of the branch.
    fn since(&self) -> Result<&Sha, Failure> {
        let head = self.record.before.head.as_ref();
        let head = head.or(self.saved.work.base.as_ref());
        head.ok_or_else(|| unknown("commit"))
    }

    async fn in_folder(&self, place: &WorkPlace, extra: &mut Extra) -> Result<Cut<Yield>, Failure> {
        let folders = &self.hub.outside.folders;
        let before = &self.record.before;
        let result = match self.record.step {
            Step::Folder => {
                let start = folders.make(place).await?;
                Yield::Folder {
                    base: start.base,
                    tree: start.tree,
                }
            }
            Step::Test => {
                let Cut::Done(tested) = folders.test(place, self.stop.clone()).await? else {
                    return Ok(Cut::Stopped);
                };
                let now = self.hub.outside.clock.now();
                extra
                    .notes
                    .push((NoteKind::Proof, test_run::note(&tested, now)));
                let passed = tested.is_fine();
                let tree = tested.tree;
                Yield::Tested { tree, passed }
            }
            Step::Commit => {
                let files = before.tree.as_ref().ok_or_else(|| unknown("files"))?;
                let message = self.hub.outside.script.message(&self.saved).await?;
                let since = self.since()?;
                Yield::Commit(folders.commit(place, since, files, &message).await?)
            }
            Step::Inspect => Yield::Inspected(self.not_accepted().await?),
            Step::Push => {
                let commit = before.head.clone().ok_or_else(|| unknown("commit"))?;
                extra.story = tokio::select! {
                    biased;
                    () = self.stop.cancelled() => return Ok(Cut::Stopped),
                    story = self.hub.outside.script.look_again(&self.saved) => story,
                };
                folders.push(place, &commit).await?;
                Yield::Pushed(commit)
            }
            Step::MergeMain => {
                // A merge that was cut short is of an older main branch.
                folders.leave_merge(place, before.head.as_ref()).await?;
                Yield::MergedMain(folders.merge_main(place, self.since()?).await?)
            }
            Step::ReadFolder => Yield::Read(folders.tree(place).await?),
            _ => return Err(unknown("step")),
        };
        Ok(Cut::Done(result))
    }

    /// The weakened checks that the user hasn't accepted.
    async fn not_accepted(&self) -> Result<Vec<WeakId>, Failure> {
        let outside = &self.hub.outside;
        let mut weak = outside.folders.inspect(&self.place()).await?;
        let accepted = outside.book.accepted(self.saved.work.id).await;
        let accepted = accepted.map_err(|error| Failure {
            why: error.to_string().trim_end_matches('.').into(),
            again: true,
        })?;
        weak.retain(|id| !accepted.contains(id));
        Ok(weak)
    }

    async fn on_github(&self) -> Ending {
        let asked = match ask(&self.hub, &self.saved, &self.record).await {
            Ok(asked) => asked,
            Err(failure) => return Ending::Is(failed(failure)),
        };
        let sent = self.hub.outside.hands.make(&asked.me, &asked.deed).await;
        match made(&self.record, &self.saved.work.repo, sent) {
            Answered::Done(result) => Ending::Is(StepEnd::Done(result)),
            Answered::Failed(failure) => Ending::Is(failed(failure)),
            Answered::Unclear => Ending::Unclear,
        }
    }
}

fn unknown(what: &str) -> Failure {
    Failure {
        why: format!("nobody knows which {what} it is about"),
        again: false,
    }
}

/// Nobody reads this, since the step counts as stopped then.
fn stopped() -> Failure {
    Failure {
        why: "it was stopped".into(),
        again: true,
    }
}

async fn let_agent(task: &Task) -> Outcome {
    let step = task.record.id;
    let place = task.place();
    let Some(conversation) = task.record.before.conversation else {
        let end = failed(unknown("conversation"));
        let spent = Spent::default();
        return Event::Ended { step, end, spent }.into();
    };
    // The agent didn't run, so its price is known as before.
    let unspent = |end| Outcome {
        price: Some((conversation.id, task.price)),
        ..Event::Ended {
            step,
            end,
            spent: Spent {
                micro_dollars: Some(0),
                ..Spent::default()
            },
        }
        .into()
    };
    let _folder = tokio::select! {
        biased;
        () = task.stop.cancelled() => return unspent(StepEnd::Stopped),
        folder = task.hub.folder(&place) => folder,
    };
    let (end, spent, story) = match task.run_agent(&place, conversation).await {
        Ok(run) => run,
        Err(failure) if task.stop.is_cancelled() => {
            drop(failure);
            return unspent(StepEnd::Stopped);
        }
        Err(failure) => return unspent(failed(failure)),
    };
    let (told, notes) = task.result(&place, &end).await;
    // Any other end can have come before it read the story.
    let has_answered = matches!(told, StepEnd::Done(_) | StepEnd::GaveUp(_));
    let event = Event::Ended {
        step,
        end: told,
        spent,
    };
    Outcome {
        event,
        price: Some((conversation.id, end.price_before_next())),
        run: Some(run_notes(step, &end)),
        story: story.filter(|_| has_answered),
        notes,
    }
}

impl Task {
    /// An error means that no agent did anything. One without its conversation has
    /// cost nothing.
    async fn run_agent(
        &self,
        place: &WorkPlace,
        conversation: Conversation,
    ) -> Result<(AgentEnd, Spent, Option<ToldStory>), Failure> {
        let (end, story) = self.run_once(place, conversation).await?;
        let spent = end.spent_since(self.price);
        if !end.is_conversation_lost || !conversation.is_started || self.stop.is_cancelled() {
            return Ok((end, spent, story));
        }
        // It has to begin anew, and that is no failed try.
        let new = Conversation {
            is_started: false,
            ..conversation
        };
        let (end, story) = self.run_once(place, new).await?;
        let again = end.spent_since(PriceBefore::New);
        Ok((end, spent.plus(again), story))
    }

    async fn run_once(
        &self,
        place: &WorkPlace,
        conversation: Conversation,
    ) -> Result<(AgentEnd, Option<ToldStory>), Failure> {
        let outside = &self.hub.outside;
        let mut record = self.record.clone();
        record.before.conversation = Some(conversation);
        let assignment = tokio::select! {
            biased;
            () = self.stop.cancelled() => return Err(stopped()),
            assignment = outside.script.job(&self.saved, &record) => assignment?,
        };
        let Assignment { mut job, story } = assignment;
        // These two are never a matter of words.
        job.conversation = conversation;
        job.rights = match record.step {
            Step::Build | Step::Fix => Rights::Write,
            _ => Rights::Read,
        };
        let agent_place = outside.folders.agent_place(place).await?;
        let id = self.saved.work.id;
        let run = outside
            .runner
            .run(&id, &agent_place, job, self.stop.clone());
        let end = run.await;
        outside.folders.leave_place(&agent_place).await;
        Ok((end, story))
    }

    /// What the step has given, as Git and the answer show it. That the program
    /// ended says nothing about its work.
    async fn result(&self, place: &WorkPlace, end: &AgentEnd) -> (StepEnd, Notes) {
        let nothing = Vec::new();
        match &end.end {
            StepEnd::Done(_) => {}
            StepEnd::Failed { .. } if self.stop.is_cancelled() => {
                return (StepEnd::Stopped, nothing);
            }
            other => return (other.clone(), nothing),
        }
        let outside = &self.hub.outside;
        let done = |result| (StepEnd::Done(result), Vec::new());
        match outside.script.read(&self.saved, &self.record, end).await {
            Reading::Plan(text) => done(Yield::Plan(text)),
            Reading::Built(answers) => match outside.folders.tree(place).await {
                Ok(tree) => done(Yield::Files { tree, answers }),
                Err(failure) => (failed(failure), nothing),
            },
            Reading::Reviewed(findings) => {
                let findings = findings.into_iter().map(|note| (NoteKind::Finding, note));
                (StepEnd::Done(Yield::Reviewed), findings.collect())
            }
            Reading::GaveUp(words) => (StepEnd::GaveUp(words), nothing),
            Reading::Failed(failure) => (failed(failure), nothing),
        }
    }
}

fn run_notes(step: Uuid, end: &AgentEnd) -> RunNotes {
    RunNotes {
        step,
        words: end.words.clone(),
        refused: end.refused.clone(),
        blocked: end.blocked.clone(),
        left_out: end.left_out.clone(),
        about_login: end.about_login.clone(),
        is_memory_open: end.is_memory_open,
    }
}
