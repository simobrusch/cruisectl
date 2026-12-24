//! What a question to the user was about, until its answer comes. The answer has
//! the same number, and much can happen while the user is thinking.

use uuid::Uuid;

use super::board::{Step, find};
use super::change::{Asked, Change, Plan, Refusal};
use super::state::State;
use super::text::{self, Label};
use super::undo::Undo;
use crate::domain::{Action, StatusId, Story, StoryKey};

/// Questions of one client that can still be answered.
const MOST_OPEN: usize = 10;

pub struct Question {
    /// What an undo takes back. `None` if the question is about a new move.
    undo: Option<Undo>,
    /// Only for moves: other changes don't overwrite what a colleague did.
    story: Option<Seen>,
    /// Whether the user has already said yes to all that the engine asks.
    is_agreed: bool,
}

/// A story as it was when the question came up.
struct Seen {
    key: StoryKey,
    /// Two if another change of ours was still on its way.
    statuses: Vec<StatusId>,
    owner: Option<String>,
}

impl State {
    /// Plans a new action, or goes on with the one that this answers. The yes in
    /// the result is one that still counts.
    pub fn plan_any(&mut self, asked: Asked, action: &Action) -> (Asked, Result<Plan, Refusal>) {
        let Some(question) = self.take_question(asked, action) else {
            let planned = match action {
                Action::SkipUndo => Err(nothing_to_undo(text::NOTHING_TO_UNDO)),
                Action::Undo { .. } => self.plan_undo(asked, action),
                _ => self.plan(asked, action),
            };
            return (asked, planned);
        };
        let asked = Asked {
            confirmed: self.is_confirmed(asked, &question, action),
            ..asked
        };
        let planned = self.plan_answer(asked, &question, action);
        // The user can send the same answer again.
        if let (Err(Refusal::Busy(_) | Refusal::Later(..)), Some(client)) = (&planned, asked.client)
        {
            self.questions.insert((client, asked.request), question);
        }
        (asked, planned)
    }

    fn take_question(&mut self, asked: Asked, action: &Action) -> Option<Question> {
        let question = self.questions.remove(&(asked.client?, asked.request))?;
        let is_answer = match action {
            Action::Undo { .. } => {
                question.undo.is_some() && (asked.confirmed || action.is_answered_undo())
            }
            Action::SkipUndo => question.undo.is_some(),
            Action::MoveStory { key, .. } => {
                let story = question.story.as_ref().map(|story| &story.key);
                question.undo.is_none() && story == Some(key)
            }
            Action::Rank { .. } | Action::SetSprint { .. } => false,
        };
        is_answer.then_some(question)
    }

    /// A yes was only about the owner that the user saw, and not about another undo.
    fn is_confirmed(&self, asked: Asked, question: &Question, action: &Action) -> bool {
        let is_skipped = *action == Action::SkipUndo;
        let has_owner = |seen: &Seen| {
            let story = find(&self.board.stories, &seen.key);
            story.is_some_and(|story| owner(story) == seen.owner)
        };
        let is_agreed = asked.confirmed || question.is_agreed;
        is_agreed && !is_skipped && question.story.as_ref().is_none_or(has_owner)
    }

    fn plan_answer(
        &mut self,
        asked: Asked,
        question: &Question,
        action: &Action,
    ) -> Result<Plan, Refusal> {
        if let (Some(undo), Action::SkipUndo) = (&question.undo, action) {
            return self.skip_undo(asked, undo.id);
        }
        let place = question.story.as_ref().and_then(|seen| {
            let place = self.new_place(seen)?;
            Some(text::moved(&seen.key, &place))
        });
        match (&question.undo, place) {
            (Some(undo), Some(why)) => {
                if let Some(client) = asked.client {
                    self.forget_undo(client, undo.id);
                }
                Err(Refusal::No(Label::refused_undo(&undo.back.keys()), why))
            }
            (Some(undo), None) => self.undo_meant(asked, undo, action),
            (None, Some(why)) => {
                let (step, place) = self.step(action, &self.board.stories);
                Err(Refusal::No(Label::new(step.keys(), &place), why))
            }
            (None, None) => self.plan(asked, action),
        }
    }

    /// The status that the story got since then, from whomever.
    fn new_place(&self, seen: &Seen) -> Option<String> {
        let shown = self.shown_stories();
        let story = find(&shown, &seen.key)?;
        let is_new = !seen.statuses.contains(&story.status.id);
        is_new.then(|| story.status.name.clone())
    }

    /// Leaves out this one and all newer ones. It is only forgotten once the one
    /// before it has its turn, because without that nothing happened.
    fn skip_undo(&mut self, asked: Asked, skipped: u64) -> Result<Plan, Refusal> {
        let nothing = || nothing_to_undo(text::NOTHING_OLDER);
        let client = asked.client.ok_or_else(nothing)?;
        let mut undos = self.undo.get(&client).into_iter().flatten();
        let older = undos.rfind(|undo| undo.id < skipped).cloned();
        let older = older.ok_or_else(nothing)?;
        let planned = self.start_undo(asked, &older, &Action::undo(older.id));
        if matches!(planned, Ok(_) | Err(Refusal::Ask(_))) {
            self.forget_undo(client, skipped);
        }
        planned
    }

    /// The last checks of a change that starts from `stories`, or else from the
    /// board. Remembers the question if there is one.
    pub fn admit_or_ask(
        &mut self,
        change: Change,
        asked: Asked,
        stories: Option<&[Story]>,
        undo: Option<&Undo>,
    ) -> Result<Change, Refusal> {
        let step = change.steps.front().cloned();
        let stories = stories.unwrap_or(&self.board.stories);
        let admitted = self.admit(change, asked, stories);
        if let (Err(Refusal::Ask(_)), Some(client)) = (&admitted, asked.client) {
            self.remember((client, asked.request), step.as_ref(), undo.cloned(), false);
        }
        admitted
    }

    /// Jira has a question about this change, to which the user had agreed.
    pub fn await_answer(&mut self, change: &Change) {
        let Some(client) = change.client else {
            return;
        };
        let mut undos = self.undo.get(&client).into_iter().flatten();
        let undo = undos.find(|undo| Some(undo.id) == change.undoes).cloned();
        if undo.is_some() || change.undoes.is_none() {
            let step = change.steps.front();
            self.remember((client, change.request), step, undo, true);
        }
    }

    fn remember(
        &mut self,
        asked: (Uuid, u64),
        step: Option<&Step>,
        undo: Option<Undo>,
        is_agreed: bool,
    ) {
        let question = Question {
            undo,
            story: step.and_then(|step| self.seen(step)),
            is_agreed,
        };
        self.questions.insert(asked, question);
        self.forget_old_questions(asked.0);
    }

    /// Nobody says that a question was cancelled. The numbers only grow.
    fn forget_old_questions(&mut self, client: Uuid) {
        let numbers = self.questions.keys().filter(|(asked, _)| *asked == client);
        let mut numbers: Vec<u64> = numbers.map(|(_, number)| *number).collect();
        numbers.sort_unstable_by(|a, b| b.cmp(a));
        for number in numbers.into_iter().skip(MOST_OPEN) {
            self.questions.remove(&(client, number));
        }
    }

    fn seen(&self, step: &Step) -> Option<Seen> {
        let Step::Move { key, from, .. } = step else {
            return None;
        };
        let story = find(&self.board.stories, key)?;
        // If Jira refuses the change before it, the story goes back.
        let before = self.is_busy(std::slice::from_ref(key));
        let before = before.then(|| story.status.id.clone());
        Some(Seen {
            key: key.clone(),
            statuses: [from.id.clone()].into_iter().chain(before).collect(),
            owner: owner(story),
        })
    }
}

fn owner(story: &Story) -> Option<String> {
    story.assignee.as_ref().map(|person| person.id.clone())
}

pub fn nothing_to_undo(why: &str) -> Refusal {
    Refusal::No(Label::refused_undo(&[]), why.into())
}
