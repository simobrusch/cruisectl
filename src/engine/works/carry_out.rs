//! Does one step for real, once.

use std::sync::Arc;

use tokio::time::Instant;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::deeds::{Answered, ask, made};
use super::drive::Outcome;
use super::outside::{Assignment, Cut, Failure, Given, NoJob, Reading};
use super::shelf::Hub;
use super::test_run;
use crate::agent::{AgentEnd, PriceBefore, Rights};
use crate::clean::clean;
use crate::domain::Sha;
use crate::domain::weakened::SeenChange;
use crate::domain::work::RunNotes;
use crate::domain::work::{
    Conversation, Event, Found, Spent, Step, StepEnd, StepRecord, WorkPlace, Yield,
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
    /// All weakened checks, also those that the user has accepted.
    Inspected(Vec<SeenChange>),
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

pub(super) async fn carry_out(mut task: Task) -> Outcome {
    // This clock stands still while the computer sleeps.
    let began = Instant::now();
    if task.record.step.needs_agent() {
        return let_agent(&task).await;
    }
    let mut extra = Extra::default();
    let mut weakened = None;
    let ending = match task.accepted_anew().await {
        Ok(anew) => {
            if anew.is_some() {
                task.saved.beside.weakened.clone_from(&anew);
                weakened = anew;
            }
            task.on_this_computer_or_github(&mut extra).await
        }
        Err(ending) => ending,
    };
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
        Ending::Inspected(seen) => {
            let open = seen.iter().filter(|seen| seen.agreed.is_none());
            let open = open.map(|seen| seen.change.id().clone()).collect();
            weakened = Some(seen);
            let end = StepEnd::Done(Yield::Inspected(open));
            Event::Ended { step, end, spent }
        }
        Ending::Unclear => Event::Found {
            step,
            found: Found::Unclear,
            spent: Some(spent),
        },
    };
    Outcome {
        notes: extra.notes,
        story: extra.story,
        weakened,
        ..event.into()
    }
}

impl Task {
    fn place(&self) -> WorkPlace {
        self.saved.work.place()
    }

    async fn on_this_computer_or_github(&self, extra: &mut Extra) -> Ending {
        if self.record.step.needs_login() {
            return self.on_github().await;
        }
        let place = self.place();
        let _folder = tokio::select! {
            biased;
            () = self.stop.cancelled() => return Ending::Is(StepEnd::Stopped),
            folder = self.hub.folder(&place) => folder,
        };
        if self.record.step == Step::Inspect {
            return match self.inspect(&place).await {
                Ok(seen) => Ending::Inspected(seen),
                Err(failure) => Ending::Is(failed(failure)),
            };
        }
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

    /// The weakened checks, each with the yes of the user if it has one.
    async fn inspect(&self, place: &WorkPlace) -> Result<Vec<SeenChange>, Failure> {
        let outside = &self.hub.outside;
        let weak = outside.folders.inspect(place).await?;
        let accepted = outside.book.accepted(self.saved.work.id).await;
        let accepted = accepted.map_err(|error| Failure {
            why: error.to_string().trim_end_matches('.').into(),
            again: true,
        })?;
        let seen = weak.into_iter().map(|change| {
            let mut accepted = accepted.iter();
            let agreed = accepted.find(|(id, _)| id == change.id());
            let agreed = agreed.map(|(_, agreed)| agreed.clone());
            SeenChange { change, agreed }
        });
        Ok(seen.collect())
    }

    /// The text of the pull request tells what the user has accepted. If the list got
    /// lost, this makes it anew. `None` if there is no need, or if something was never
    /// accepted: then the text says that nobody knows the list.
    async fn accepted_anew(&self) -> Result<Option<Vec<SeenChange>>, Ending> {
        let has_text = matches!(self.record.step, Step::Open | Step::Describe);
        if !has_text || self.saved.beside.weakened.is_some() {
            return Ok(None);
        }
        let place = self.place();
        let _folder = tokio::select! {
            biased;
            () = self.stop.cancelled() => return Err(Ending::Is(StepEnd::Stopped)),
            folder = self.hub.folder(&place) => folder,
        };
        match self.inspect(&place).await {
            Ok(seen) => {
                let is_known = seen.iter().all(|seen| seen.agreed.is_some());
                Ok(is_known.then_some(seen))
            }
            Err(failure) if failure.again => Err(Ending::Is(failed(failure))),
            // Without the folder, for example, the work can still tell what it did.
            Err(_) => Ok(None),
        }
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

/// What an agent was told, as far as it matters after its end.
struct Told {
    story: Option<ToldStory>,
    given: Option<Given>,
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
    let nothing = Spent {
        micro_dollars: Some(0),
        ..Spent::default()
    };
    let without_agent = |event: Event| Outcome {
        price: Some((conversation.id, task.price)),
        ..event.into()
    };
    let unspent = |end| {
        let spent = nothing;
        without_agent(Event::Ended { step, end, spent })
    };
    let _folder = tokio::select! {
        biased;
        () = task.stop.cancelled() => return unspent(StepEnd::Stopped),
        folder = task.hub.folder(&place) => folder,
    };
    let (end, spent, told) = match task.run_agent(&place, conversation).await {
        Ok(run) => run,
        Err(_) if task.stop.is_cancelled() => return unspent(StepEnd::Stopped),
        Err(NoJob::Unreachable) => return unspent(StepEnd::Unreachable),
        Err(NoJob::Failed(failure)) => return unspent(failed(failure)),
        Err(NoJob::Closed(pr)) => {
            return without_agent(Event::Found {
                step,
                found: Found::ClosedPr(pr),
                spent: Some(nothing),
            });
        }
        Err(NoJob::NothingToDo { tree, not_told }) => {
            return unspent(StepEnd::Done(Yield::Files {
                tree,
                answers: Vec::new(),
                not_told,
            }));
        }
        Err(NoJob::OnlyWords { tree, points }) => {
            return unspent(StepEnd::Done(Yield::OnlyWords { tree, points }));
        }
    };
    let Told { story, given } = told;
    let (told, notes) = task.result(&place, given.as_ref(), &end).await;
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
        weakened: None,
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
    ) -> Result<(AgentEnd, Spent, Told), NoJob> {
        let (end, told) = self.run_once(place, conversation).await?;
        let spent = end.spent_since(self.price);
        if !end.is_conversation_lost || !conversation.is_started || self.stop.is_cancelled() {
            return Ok((end, spent, told));
        }
        // It has to begin anew, and that is no failed try.
        let new = Conversation {
            is_started: false,
            ..conversation
        };
        let (end, told) = self.run_once(place, new).await?;
        let again = end.spent_since(PriceBefore::New);
        Ok((end, spent.plus(again), told))
    }

    async fn run_once(
        &self,
        place: &WorkPlace,
        conversation: Conversation,
    ) -> Result<(AgentEnd, Told), NoJob> {
        let outside = &self.hub.outside;
        let mut record = self.record.clone();
        record.before.conversation = Some(conversation);
        let assignment = tokio::select! {
            biased;
            () = self.stop.cancelled() => return Err(stopped().into()),
            assignment = outside.script.job(&self.saved, &record) => assignment?,
        };
        let Assignment {
            mut job,
            story,
            given,
        } = assignment;
        // These two are never a matter of words.
        job.conversation = conversation;
        job.rights = match record.step {
            Step::Build | Step::Fix => Rights::Write,
            _ => Rights::Read,
        };
        let program = job.choice.program;
        let agent_place = match record.step {
            Step::Review => {
                let commit = record.before.head.as_ref();
                let commit = commit.ok_or_else(|| unknown("commit"))?;
                outside.folders.review_place(place, commit).await?
            }
            _ => outside.folders.agent_place(place).await?,
        };
        let id = self.saved.work.id;
        let run = outside
            .runner
            .run(&id, &agent_place, job, self.stop.clone());
        let mut end = run.await;
        // The user has handed the story to another program, maybe, and it isn't that one.
        if let (Step::Review, StepEnd::Failed { why, .. }) = (record.step, &mut end.end) {
            *why = format!("{}: {why}", program.name());
        }
        outside.folders.leave_place(&agent_place).await;
        Ok((end, Told { story, given }))
    }

    /// What the step has given, as Git and the answer show it. That the program
    /// ended says nothing about its work.
    async fn result(
        &self,
        place: &WorkPlace,
        given: Option<&Given>,
        end: &AgentEnd,
    ) -> (StepEnd, Notes) {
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
        let script = &outside.script;
        match script.read(&self.saved, &self.record, given, end).await {
            Reading::Plan(text) => done(Yield::Plan(text)),
            Reading::Built(built) => match outside.folders.tree(place).await {
                Ok(tree) => {
                    let result = Yield::Files {
                        tree,
                        answers: built.answers,
                        not_told: built.not_told,
                    };
                    (StepEnd::Done(result), about_findings(built.notes))
                }
                Err(failure) => (failed(failure), nothing),
            },
            Reading::Reviewed(findings) => {
                (StepEnd::Done(Yield::Reviewed), about_findings(findings))
            }
            Reading::GaveUp(words) => (StepEnd::GaveUp(words), nothing),
            Reading::Failed(failure) => (failed(failure), nothing),
        }
    }
}

fn about_findings(notes: Vec<Note>) -> Notes {
    let notes = notes.into_iter();
    notes.map(|note| (NoteKind::Finding, note)).collect()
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
