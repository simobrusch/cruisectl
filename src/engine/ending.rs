//! How changes end: what the board shows, what can be undone, what to say.

use std::mem;

use uuid::Uuid;

use super::board::Step;
use super::change::{Change, Progress};
use super::state::State;
use super::text;
use super::undo::{Undo, rank_place};
use crate::ports::PortError;
use crate::protocol::ActionOutcome;

const MAX_UNDO: usize = 20;

/// Why Jira did not make a step.
#[derive(Clone, Debug)]
pub enum Failure {
    /// The change ended before its turn.
    NotSent,
    NoAnswer,
    Port(PortError),
    /// Someone else moved a story, so the step was not sent.
    Overtaken,
}

impl Failure {
    /// Whether Jira may have made the step nevertheless, at least in part.
    fn is_unclear(&self, step: &Step) -> bool {
        match self {
            Self::NoAnswer | Self::Port(PortError::Other(_)) => true,
            Self::Port(_) => step.is_divisible(),
            Self::NotSent | Self::Overtaken => false,
        }
    }

    /// Whether only Jira can say where the stories are now.
    pub fn needs_check(&self, step: &Step) -> bool {
        // The error itself names the new column of a story.
        let elsewhere = self.is_changed() && !matches!(step, Step::Move { .. });
        elsewhere || self.is_unclear(step) || matches!(self, Self::Overtaken)
    }

    fn is_changed(&self) -> bool {
        matches!(self, Self::Port(PortError::Changed { .. }))
    }
}

impl State {
    /// The next call to Jira. A step is never adapted: someone asked for
    /// exactly this one.
    pub fn next_step(&self, id: u64) -> Option<Step> {
        let change = self.changes.iter().find(|change| change.id == id)?;
        change.steps.front().cloned()
    }

    /// Whether the step still means what it did when the change began. The
    /// board already has the earlier steps of the change.
    pub fn fits(&self, step: &Step) -> bool {
        step.fits(&self.board.stories)
    }

    /// Call this right before the next step is sent, or not if it fails. From
    /// here on Jira may have it: a stop before the real call is as unclear.
    pub fn send_off(&mut self, id: u64, step: &Step) -> Result<(), Failure> {
        let fits = self.fits(step);
        // After a stop there is no change any more.
        let change = self.changes.iter_mut().find(|change| change.id == id);
        let change = change.ok_or(Failure::NotSent)?;
        if !fits {
            return Err(Failure::Overtaken);
        }
        change.progress = Progress::OnItsWay;
        Ok(())
    }

    /// What became of the step, before a sync looks at it.
    pub fn answered(&mut self, id: u64, progress: Progress) {
        if let Some(change) = self.changes.iter_mut().find(|change| change.id == id) {
            change.progress = progress;
        }
    }

    /// Jira took the next step, so it is no longer only a wish. `synced` if
    /// the board already comes from a fetch after it.
    pub fn step_done(&mut self, id: u64, synced: bool) {
        let change = self.changes.iter_mut().find(|change| change.id == id);
        if let Some(change) = change
            && let Some(step) = change.steps.pop_front()
        {
            change.done.push(step.clone());
            self.goes_on(id);
            if synced {
                return;
            }
            // A sync may have brought newer data while Jira was answering.
            step.apply_again(&mut self.board.stories);
            self.settle(step);
        }
    }

    /// Saves a finished step, and keeps a move in case a sync brings older data.
    fn settle(&mut self, step: Step) {
        if matches!(step, Step::Move { .. }) {
            self.settled.push(step);
        }
        self.save_board();
    }

    /// Removes the change, tells how it ended, and remembers the way back.
    /// `checked` if a sync has asked Jira since the last call.
    pub fn finish(&mut self, id: u64, checked: bool) -> ActionOutcome {
        let Some(at) = self.changes.iter().position(|change| change.id == id) else {
            let why = text::unclear("Your change", None, false, false);
            return ActionOutcome::Failed(why);
        };
        let mut change = self.changes.remove(at);
        let failure = match mem::replace(&mut change.progress, Progress::NotSent) {
            Progress::NotSent => Failure::NotSent,
            Progress::OnItsWay => Failure::NoAnswer,
            Progress::Taken => {
                change.done.extend(change.steps.pop_front());
                Failure::NotSent
            }
            Progress::Failed(failure) => failure,
        };
        let outcome = if change.steps.is_empty() {
            let stories = &self.board.stories;
            let back = change.back.clone().map(|back| back.after(stories));
            self.update_undo(&change, back.map(|back| Undo { id, back }), true);
            ActionOutcome::Done(change.label.done.clone())
        } else {
            self.fail(&change, &failure, checked)
        };
        let result = match &outcome {
            ActionOutcome::Failed(why) => why,
            _ => "ok",
        };
        self.log_action(&change.label, result);
        if matches!(outcome, ActionOutcome::Failed(_)) {
            self.drop_after(&change.keys);
        }
        self.start_waiting();
        outcome
    }

    fn fail(&mut self, change: &Change, failure: &Failure, checked: bool) -> ActionOutcome {
        // An answered sync says more than an earlier offline error.
        self.offline |= !checked && matches!(failure, Failure::Port(PortError::Offline));
        let checked = checked && !self.is_in_doubt(change);
        let step = change.steps.front();
        let unclear = step.is_some_and(|step| failure.is_unclear(step));
        let stories = &self.board.stories;
        let worked = unclear && checked && change.steps.iter().all(|step| step.holds(stories));
        let found = change.back.clone().filter(|_| unclear && checked);
        let made = found.and_then(|back| back.made(stories));
        let in_part = checked && step.is_some_and(|step| step.holds_for_any(stories));
        // After a plain refusal, the user may try the same undo again.
        let spent =
            worked || failure.is_changed() || !change.done.is_empty() || (unclear && in_part);
        self.update_undo(
            change,
            made.map(|back| Undo {
                id: change.id,
                back,
            }),
            spent,
        );
        if worked {
            return ActionOutcome::Done(change.label.done.clone());
        }
        let why = step.map_or_else(String::new, |step| {
            self.reason(change, step, failure, unclear, checked)
        });
        ActionOutcome::Failed(if change.done.is_empty() {
            why
        } else {
            text::partly_undone(&why)
        })
    }

    /// Adds the way back from a change, or drops the one that an undo used.
    fn update_undo(&mut self, change: &Change, undo: Option<Undo>, spent: bool) {
        if let Some(undo) = &undo {
            self.hand_to_undo(undo);
        }
        let Some(client) = change.client else {
            return;
        };
        if let Some(undone) = change.undoes.filter(|_| spent) {
            self.forget_undo(client, undone);
        }
        if let Some(undo) = undo {
            let list = self.undo.entry(client).or_default();
            list.push(undo);
            list.sort_by_key(|undo| undo.id);
            list.drain(..list.len().saturating_sub(MAX_UNDO));
        }
    }

    fn reason(
        &mut self,
        change: &Change,
        step: &Step,
        failure: &Failure,
        unclear: bool,
        checked: bool,
    ) -> String {
        let error = match failure {
            Failure::NotSent if change.done.is_empty() => return text::unchanged(text::NOT_SENT),
            Failure::NotSent => return self.with_rest("", change, 0),
            Failure::Overtaken => return self.with_rest(text::OVERTAKEN, change, 0),
            Failure::NoAnswer => None,
            Failure::Port(error) => Some(error),
        };
        let why = match error {
            Some(PortError::Changed { now }) if !unclear => self.take_theirs(step, now),
            Some(PortError::Offline) if !unclear && change.done.is_empty() => text::OFFLINE.into(),
            Some(error) if !unclear => text::one_line(&error.to_string()),
            _ => return self.unclear(change, step, error, checked),
        };
        if change.done.is_empty() {
            return why;
        }
        self.with_rest(&why, change, 0)
    }

    /// Names the step that Jira may have made, and leaves it out of the rest.
    fn unclear(
        &self,
        change: &Change,
        step: &Step,
        error: Option<&PortError>,
        checked: bool,
    ) -> String {
        let is_only_step = change.done.is_empty() && change.steps.len() == 1;
        let target = if is_only_step {
            text::who(step.keys())
        } else {
            self.name(step)
        };
        let why = text::unclear(&target, error, step.is_divisible(), checked);
        self.with_rest(&why, change, 1)
    }

    /// Adds what was done, and what was not after the first `told` steps.
    fn with_rest(&self, why: &str, change: &Change, told: usize) -> String {
        if change.done.is_empty() && told == 0 {
            return text::unchanged(why);
        }
        let left = self.names(change.steps.iter().skip(told));
        text::with_rest(why, &self.names(&change.done), &left)
    }

    /// Steps for the user. Many ranks are told as one.
    fn names<'a>(&self, steps: impl IntoIterator<Item = &'a Step>) -> String {
        let is_rank = |step: &&Step| matches!(step, Step::Rank { .. });
        let (ranks, others): (Vec<&Step>, Vec<&Step>) = steps.into_iter().partition(is_rank);
        let mut names: Vec<String> = others.into_iter().map(|step| self.name(step)).collect();
        if ranks.len() > text::MAX_NAMED {
            names.push(format!("the order of {} stories", ranks.len()));
        } else {
            names.extend(ranks.into_iter().map(|step| self.name(step)));
        }
        names.join("; ")
    }

    /// A step for the user, such as `PAY-1 before PAY-2`.
    fn name(&self, step: &Step) -> String {
        let place = match step {
            Step::Move { to, .. } => format!("to {to}"),
            Step::Rank { .. } => rank_place(step),
            Step::Sprint { sprint, .. } => {
                format!("to {}", text::sprint_name(*sprint, &self.board.sprints))
            }
        };
        text::one_line(&format!("{} {place}", text::who(step.keys())))
    }

    /// Someone else was faster: shows the story where they put it.
    fn take_theirs(&mut self, step: &Step, now: &str) -> String {
        if let Step::Move { key, from, .. } = step {
            let theirs = Step::Move {
                key: key.clone(),
                from: from.clone(),
                to: now.into(),
            };
            theirs.apply(&mut self.board.stories);
            self.settle(theirs);
        }
        let key = step.keys().first();
        let why = key.map(|key| text::moved_by_someone(key, now));
        text::one_line(&why.unwrap_or_default())
    }

    pub fn forget_undo(&mut self, client: Uuid, id: u64) {
        if let Some(list) = self.undo.get_mut(&client) {
            list.retain(|undo| undo.id != id);
        }
    }

    pub fn forget_client(&mut self, client: Uuid) {
        self.undo.remove(&client);
        self.questions.retain(|(asked, _), _| *asked != client);
        let waiting = self.wishes.iter_mut().map(|wish| &mut wish.change);
        for change in self.changes.iter_mut().chain(waiting) {
            change.client = change.client.filter(|id| *id != client);
        }
    }
}
