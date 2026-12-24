//! Changes on their way to Jira, and the checks before they start.

use std::collections::VecDeque;
use std::slice;

use uuid::Uuid;

use super::board::{Step, Target, find};
use super::failure::Failure;
use super::state::State;
use super::text::{self, Label};
use super::undo::{Back, rank_place};
use super::wish::Wish;
use crate::domain::{Action, Spot, Story, StoryKey, confirmation, sprint_question};
use crate::ports;
use crate::protocol::ActionOutcome;

/// A change that Jira has not finished yet. The board shows it already.
#[derive(Clone, Debug)]
pub struct Change {
    pub id: u64,
    /// `None` once the client has left.
    pub client: Option<Uuid>,
    /// The number that the client gave it.
    pub request: u64,
    pub label: Label,
    /// Where the stories go, such as `to Done`.
    pub place: String,
    pub keys: Vec<StoryKey>,
    /// The steps that Jira has not taken yet.
    pub steps: VecDeque<Step>,
    /// The steps that Jira has taken.
    pub done: Vec<Step>,
    /// Where the last call told Jira that its story is, if it was a rank.
    pub sent_from: Option<Spot>,
    /// Where an undo found its stories before it ranked the first one. If someone
    /// else moves one while it waits, the board shows that, but this doesn't.
    pub expected: Vec<(StoryKey, Spot)>,
    /// The stories that Jira refused, while others moved.
    pub refused: Vec<ports::Refusal>,
    /// Whether an undo is half done and goes on once Jira's lists agree.
    pub waits_for_lists: bool,
    /// Why Jira did not take the last try, until the next one is sent. If there
    /// is none, the user has to hear this.
    pub turned_down: Option<Failure>,
    /// Where the first of `steps` stands.
    pub progress: Progress,
    /// The way back; `None` for an undo, which is not undoable.
    pub back: Option<Back>,
    /// The number of the change that this one undoes.
    pub undoes: Option<u64>,
}

/// How far a step got.
#[derive(Clone, Debug)]
pub enum Progress {
    NotSent,
    /// Jira has not answered yet.
    OnItsWay,
    Taken,
    Failed(Failure),
}

impl Change {
    /// Whether a new fetch shows what the last call to Jira did.
    pub fn is_answered(&self) -> bool {
        matches!(self.progress, Progress::Taken | Progress::Failed(_))
    }

    /// Whether Jira never got anything of it.
    pub fn is_untouched(&self) -> bool {
        self.done.is_empty() && matches!(self.progress, Progress::NotSent)
    }

    pub fn is_on_its_way(&self) -> bool {
        matches!(self.progress, Progress::OnItsWay)
    }

    /// Whether the user chose a way or filled in fields for it.
    pub fn is_answer(&self) -> bool {
        let is_answer = |step: &Step| match step {
            Step::Move { via, fields, .. } => via.is_some() || !fields.is_empty(),
            Step::Rank { .. } | Step::Sprint { .. } => false,
        };
        self.steps.front().is_some_and(is_answer)
    }

    pub fn refused_keys(&self) -> Vec<StoryKey> {
        self.refused.iter().map(|story| story.key.clone()).collect()
    }
}

/// Who asked for a change, and how.
#[derive(Clone, Copy)]
pub struct Asked {
    pub id: u64,
    pub client: Option<Uuid>,
    /// The number that the client gave it. A yes to a question has it again.
    pub request: u64,
    pub confirmed: bool,
}

/// What to do with a change that is fine.
pub enum Plan {
    Start(Change),
    /// Another change is not finished: of the same story, or see
    /// [`State::has_to_wait`].
    Wait(Change),
    /// It only took back what was not sent yet. The text is for the user.
    Nothing(String),
}

/// Why a change does not start.
pub enum Refusal {
    Ask(String),
    /// Is not logged: it can come with every key press, and says nothing new.
    Busy(StoryKey),
    No(Label, String),
    /// Like `No`, but the same answer to a question can work in a moment.
    Later(Label, String),
}

/// The story that a rank step puts another one before.
fn neighbor(step: &Step) -> Option<&StoryKey> {
    match step {
        Step::Rank { before, .. } => before.as_ref(),
        _ => None,
    }
}

impl State {
    /// Shows the change on the board and returns its number, or how it ended
    /// already. It may have to wait: see [`State::turn_of`].
    pub fn begin(
        &mut self,
        client: Uuid,
        request: u64,
        action: Action,
        confirmed: bool,
    ) -> Result<u64, ActionOutcome> {
        let asked = Asked {
            id: self.next_id(),
            client: Some(client),
            request,
            confirmed,
        };
        let (asked, planned) = self.plan_any(asked, &action);
        let planned = match planned {
            Err(Refusal::No(label, _)) if self.stop.is_on => {
                Err(Refusal::No(label, text::STOPPING.into()))
            }
            planned => planned,
        };
        let begun = match planned {
            Ok(Plan::Start(change)) => Ok(self.start(change)),
            Ok(Plan::Wait(change)) => Ok(self.wait(change, action, asked)),
            Ok(Plan::Nothing(text)) => Err(ActionOutcome::Done(text)),
            Err(refusal) => Err(self.refuse(refusal)),
        };
        // An undo may have dropped what others waited for.
        self.start_waiting();
        begun
    }

    /// From now on the change can be sent.
    pub fn start(&mut self, change: Change) -> u64 {
        let id = change.id;
        self.touch_orders(&change);
        self.log_start(id, &change.label);
        #[cfg(test)]
        self.started_from.insert(id, self.board.stories.clone());
        self.changes.push(change);
        id
    }

    pub fn refuse(&mut self, refusal: Refusal) -> ActionOutcome {
        match refusal {
            Refusal::Ask(question) => ActionOutcome::NeedsConfirmation(question),
            Refusal::Busy(key) => ActionOutcome::Busy(text::one_line(&text::busy(&key))),
            Refusal::No(label, why) => {
                let why = text::one_line(&why);
                self.log_action(&label, &why);
                ActionOutcome::Failed(why)
            }
            Refusal::Later(label, why) => {
                self.log_action(&label, &why);
                ActionOutcome::Busy(why)
            }
        }
    }

    pub fn plan(&mut self, asked: Asked, action: &Action) -> Result<Plan, Refusal> {
        let keys = action_keys(action);
        let is_undo = |wish: &&Wish| wish.change.undoes.is_some();
        let undos = self.wishes.iter().filter(is_undo);
        // Nobody can tell what to do after it before it was tried.
        if let Some(key) = undos
            .flat_map(|undo| &undo.change.keys)
            .find(|key| keys.contains(key))
        {
            return Err(Refusal::Busy(key.clone()));
        }
        if !self.is_busy(keys) {
            let change = self.prepare(asked, action, &self.board.stories)?;
            if !self.has_to_wait(&change.steps, self.wishes.len()) {
                return Ok(Plan::Start(self.admit_or_ask(change, asked, None, None)?));
            }
        }
        // It builds on what the board shows, not on what Jira has.
        let shown = self.shown_stories();
        let change = self.prepare(asked, action, &shown)?;
        let change = self.admit_or_ask(change, asked, Some(&shown), None)?;
        Ok(Plan::Wait(change))
    }

    /// The change behind a wish, now that all before it is done. `None` if
    /// there is nothing left to do.
    pub fn on_turn(&mut self, wish: &Wish) -> Result<Option<Change>, Refusal> {
        // The client may have left.
        let client = wish.change.client;
        let asked = Asked {
            client,
            ..wish.asked
        };
        if wish.change.undoes.is_some() {
            let nothing = || Refusal::No(wish.change.label.clone(), text::NOTHING_TO_UNDO.into());
            let undo = wish.undo.as_ref().ok_or_else(nothing)?;
            return self.undo_change(asked, undo, &wish.action).map(Some);
        }
        let stories = &self.board.stories;
        let change = self.prepare(asked, &wish.action, stories)?;
        if let Some(step) = wish.change.steps.front() {
            if !matches!(step, Step::Rank { .. }) && step.holds(stories) {
                return Ok(None);
            }
            // Nobody asked to take a story away from where a colleague put it.
            if let Some(story) = step.moved_away(stories) {
                let why = self.moved_by_someone(step, story);
                return Err(Refusal::No(change.label, why));
            }
        }
        self.admit_or_ask(change, asked, None, None).map(Some)
    }

    fn moved_by_someone(&self, step: &Step, story: &Story) -> String {
        let list = |sprint| self.board.list_name(sprint);
        let (was, now) = match step {
            Step::Move { from, .. } => (from.name.clone(), story.status.name.clone()),
            Step::Rank { from, .. } => (list(*from), list(story.sprint)),
            Step::Sprint { keys, from, .. } => {
                let mut places = keys.iter().zip(from);
                let place = places.find(|(key, _)| **key == story.key);
                let was = place.and_then(|(_, from)| *from);
                (list(was), list(story.sprint))
            }
        };
        text::moved_between(&story.key, &was, &now)
    }

    fn prepare(&self, asked: Asked, action: &Action, stories: &[Story]) -> Result<Change, Refusal> {
        let (step, place) = self.step(action, stories);
        let label = Label::new(step.keys(), &place);
        let mut involved = step.keys().iter().chain(neighbor(&step));
        let why = match (involved.find(|key| find(stories, key).is_none()), &step) {
            (Some(key), _) => Some(text::missing(key)),
            (None, Step::Rank { key, before, .. }) if before.as_ref() == Some(key) => {
                Some(text::before_itself(key))
            }
            _ if step.keys().is_empty() => Some(text::NO_STORY.into()),
            _ => None,
        };
        if let Some(why) = why {
            return Err(Refusal::No(label, why));
        }
        let back = Back::before(&step, stories);
        Ok(Change {
            id: asked.id,
            client: asked.client,
            request: asked.request,
            label,
            place,
            keys: step.keys().to_vec(),
            steps: [step].into(),
            done: Vec::new(),
            progress: Progress::NotSent,
            back,
            sent_from: None,
            expected: Vec::new(),
            refused: Vec::new(),
            waits_for_lists: false,
            turned_down: None,
            undoes: None,
        })
    }

    /// The call to Jira, and the place to name, such as `to Done`.
    pub fn step(&self, action: &Action, stories: &[Story]) -> (Step, String) {
        match action.clone() {
            Action::MoveStory {
                key,
                to,
                via,
                fields,
            } => {
                let story = find(stories, &key);
                let to = Target::column_with(to, &self.board.columns, stories);
                let place = format!("to {}", to.name);
                let step = Step::Move {
                    from: story.map(|story| story.status.clone()).unwrap_or_default(),
                    key,
                    to,
                    via,
                    fields,
                };
                (step, place)
            }
            Action::Rank { key, before } => {
                let step = Step::rank(stories, key, before);
                let place = rank_place(&step);
                (step, place)
            }
            Action::SetSprint { keys, sprint } => {
                let name = self.board.list_name(sprint);
                let mut unique: Vec<StoryKey> = Vec::new();
                for key in keys {
                    if !unique.contains(&key) {
                        unique.push(key);
                    }
                }
                let step = Step::sprint(stories, unique, sprint);
                (step, format!("to {name}"))
            }
            // `begin` sends an undo elsewhere; without stories it is refused.
            Action::Undo { .. } | Action::SkipUndo => {
                let nothing = Step::sprint(&[], Vec::new(), None);
                (nothing, String::new())
            }
        }
    }

    /// The checks that are the same for a change and for an undo. `stories` are
    /// those that the change starts from.
    pub fn admit(
        &self,
        change: Change,
        asked: Asked,
        stories: &[Story],
    ) -> Result<Change, Refusal> {
        if self.stop.is_on {
            return Err(Refusal::No(change.label, text::STOPPING.into()));
        }
        if self.offline {
            let refuse = if change.is_answer() {
                Refusal::Later
            } else {
                Refusal::No
            };
            return Err(refuse(change.label, text::OFFLINE.into()));
        }
        if let Some(key) = self.key_in_use(&change) {
            return Err(Refusal::Busy(key.clone()));
        }
        // Only now: the board may show a busy story in the list already.
        if let Some(step) = change.steps.front()
            && let Some(before) = neighbor(step)
            && !step.fits(stories)
        {
            let why = text::other_list(before);
            return Err(Refusal::No(change.label, why));
        }
        if !asked.confirmed
            && let Some(question) = self.question(&change)
        {
            return Err(Refusal::Ask(question));
        }
        Ok(change)
    }

    /// One question for all steps. An undo can put stories into several sprints.
    fn question(&self, change: &Change) -> Option<String> {
        let shown = self.snapshot();
        let sprints = change.steps.iter().filter_map(|step| match step {
            Step::Sprint { keys, sprint, .. } => Some((keys.as_slice(), *sprint)),
            _ => None,
        });
        let sprints: Vec<_> = sprints.collect();
        sprint_question(&sprints, change.undoes.is_some(), &shown).or_else(|| {
            let mut actions = change.steps.iter().map(Step::action);
            actions.find_map(|action| confirmation(&action, &shown))
        })
    }

    /// A story that has to stay where it is until another change is done. A
    /// rank needs its neighbor where it is. Another story may still be ranked
    /// before the same neighbor.
    fn key_in_use<'a>(&'a self, change: &'a Change) -> Option<&'a StoryKey> {
        let waiting = self.wishes.iter().map(|wish| &wish.change);
        let others = || self.changes.iter().chain(waiting.clone());
        let needed: Vec<&StoryKey> = others()
            .flat_map(|other| &other.steps)
            .filter_map(neighbor)
            .collect();
        // Other changes wait for their turn, but an undo does not.
        let is_taken = |key: &StoryKey| {
            let mut older = others().filter(|other| other.id < change.id);
            change.undoes.is_some() && older.any(|other| other.keys.contains(key))
        };
        let mut neighbors = change.steps.iter().filter_map(neighbor);
        let mut keys = change.keys.iter();
        keys.find(|key| needed.contains(key) || is_taken(key))
            .or_else(|| neighbors.find(|key| others().any(|other| other.keys.contains(key))))
    }
}

fn action_keys(action: &Action) -> &[StoryKey] {
    match action {
        Action::MoveStory { key, .. } | Action::Rank { key, .. } => slice::from_ref(key),
        Action::SetSprint { keys, .. } => keys,
        Action::Undo { .. } | Action::SkipUndo => &[],
    }
}
