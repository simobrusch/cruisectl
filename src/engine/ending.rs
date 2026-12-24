//! How changes end: what the board shows, what can be undone, what to say.

use std::mem;

use uuid::Uuid;

use super::answer::follow;
use super::board::{Step, Target, find};
use super::call::Call;
use super::change::{Change, Progress};
use super::failure::Failure;
use super::state::State;
use super::sync::Round;
use super::text::{self, Label};
use super::undo::{Undo, places_to_leave, rank_place};
use crate::domain::StoryKey;
use crate::ports::PortError;
use crate::protocol::ActionOutcome;

const MAX_UNDO: usize = 20;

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

    /// Whether there is nothing to send, so that the step is done already.
    pub fn needs_no_call(&self, step: &Step) -> bool {
        self.fits(step) && Call::of(step, &self.board.stories) == Some(Call::Nothing)
    }

    /// Call this right before the next step is sent, or not if it fails. From
    /// here on Jira may have it: a stop before the real call is as unclear.
    pub fn send_off(&mut self, id: u64, step: &Step) -> Result<Call, Failure> {
        let call = Call::of(step, &self.board.stories).filter(|_| self.fits(step));
        // After a stop there is no change any more.
        let change = self.changes.iter_mut().find(|change| change.id == id);
        let change = change.ok_or(Failure::NotSent)?;
        let mut call = call.ok_or(Failure::Overtaken)?;
        if let Call::Rank(rank) = &mut call
            && change.undoes.is_some()
        {
            if change.expected.is_empty() {
                change.expected = places_to_leave(&change.steps, &self.board.stories);
            }
            let mut expected = change.expected.iter();
            if let Some((_, spot)) = expected.find(|(key, _)| *key == rank.key) {
                rank.expected = spot.clone();
            }
        }
        change.progress = Progress::OnItsWay;
        change.turned_down = None;
        change.sent_from = match &call {
            Call::Rank(rank) => Some(rank.expected.clone()),
            _ => None,
        };
        self.note_recent(id);
        Ok(call)
    }

    /// Jira got the next step of the change just now, or answered it.
    pub fn note_recent(&mut self, id: u64) {
        let change = self.changes.iter().find(|change| change.id == id);
        let step = change.and_then(|change| change.steps.front());
        let stories = step.into_iter().flat_map(Step::keys);
        let stories = stories.filter_map(|key| find(&self.board.stories, key));
        self.recent.note(stories.map(|story| story.id.clone()));
    }

    /// What became of the step, before a sync looks at it.
    pub fn answered(&mut self, id: u64, progress: Progress) {
        self.note_recent(id);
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
            if synced && !self.is_unread(&step) {
                return;
            }
            // A sync may have brought newer data while Jira was answering.
            step.apply_again(&mut self.board.stories);
            if matches!(step, Step::Move { .. }) {
                self.settled.push(step);
            }
            self.save_board();
        }
    }

    /// Removes the change, tells how it ended, and remembers the way back.
    /// `check` is how a sync since the last call ended.
    pub fn finish(&mut self, id: u64, check: Round) -> ActionOutcome {
        let checked = check == Round::Worked;
        let Some(at) = self.changes.iter().position(|change| change.id == id) else {
            let why = text::unclear("Your change", None, false, text::NOT_CHECKED);
            return ActionOutcome::Failed(why);
        };
        let mut change = self.changes.remove(at);
        let failure = match mem::replace(&mut change.progress, Progress::NotSent) {
            Progress::NotSent => change.turned_down.take().unwrap_or(Failure::NotSent),
            Progress::OnItsWay => Failure::NoAnswer,
            Progress::Taken => {
                change.done.extend(change.steps.pop_front());
                Failure::NotSent
            }
            Progress::Failed(failure) => failure,
        };
        let is_made = change.steps.is_empty() || self.worked(&change, &failure, checked);
        let outcome = if change.steps.is_empty() {
            self.complete(&change)
        } else {
            self.fail(&change, &failure, checked)
        };
        self.log_end(id, &change.label, &text::result(&outcome));
        let is_unseen = self.is_unseen(&change, &failure, checked);
        if is_made {
            self.drop_after(&change.refused_keys());
        } else if is_unseen && failure.is_silence() {
            self.drop_after_silence(&change);
        } else if is_unseen {
            self.drop_after_doubt(&change);
        } else {
            self.drop_after(&change.keys);
        }
        self.start_waiting();
        outcome
    }

    /// Whether nobody could see what became of the next step.
    fn is_unseen(&self, change: &Change, failure: &Failure, checked: bool) -> bool {
        failure.is_unclear() && (!checked || self.is_in_doubt(change))
    }

    /// Jira made every step, though it may have refused some of the stories.
    fn complete(&mut self, change: &Change) -> ActionOutcome {
        let stories = &self.board.stories;
        let back = change.back.clone().map(|back| back.after(stories));
        let undo = back.map(|back| Undo {
            id: change.id,
            back,
        });
        // After a plain refusal, the user may try the same undo again.
        let is_refused = change.done.is_empty() && !change.refused.is_empty();
        self.update_undo(change, undo, !is_refused);
        outcome_of(change)
    }

    /// Whether a check found that Jira made all steps in spite of an unclear
    /// answer.
    fn worked(&self, change: &Change, failure: &Failure, checked: bool) -> bool {
        let checked = checked && !self.is_in_doubt(change);
        let unclear = failure.is_unclear();
        let stories = &self.board.stories;
        unclear && checked && change.steps.iter().all(|step| step.holds(stories))
    }

    fn fail(&mut self, change: &Change, failure: &Failure, checked: bool) -> ActionOutcome {
        // An answered sync says more than an earlier offline error.
        self.offline |= !checked && matches!(failure, Failure::Port(PortError::Offline));
        let worked = self.worked(change, failure, checked);
        let checked = checked && !self.is_in_doubt(change);
        let step = change.steps.front();
        let unclear = failure.is_unclear();
        let stories = &self.board.stories;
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
            if let Some(Step::Move { key, to, .. }) = step
                && let Some(story) = find(&self.board.stories, key)
            {
                follow(&mut self.wishes, key, &to.shown, &story.status);
            }
            return outcome_of(change);
        }
        let why = step.map_or_else(String::new, |step| {
            self.reason(change, step, failure, unclear, checked)
        });
        if let (Failure::Port(error), Some(Step::Move { key, to, .. })) = (failure, step)
            && let Some(question) = question(error, key, to)
        {
            self.await_answer(change);
            return question;
        }
        if failure.is_for_now() && change.is_answer() {
            self.await_answer(change);
            return ActionOutcome::Busy(why);
        }
        let why = if change.done.is_empty() {
            why
        } else {
            text::partly_undone(&why)
        };
        let refused = text::one_line(&text::refused(&change.refused));
        ActionOutcome::Failed(format!("{refused} {why}").trim_start().into())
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
        &self,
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
            Failure::NotLogged(why) => return text::unchanged(&text::not_logged(why)),
            Failure::NoAnswer => None,
            Failure::Port(error) => Some(error),
        };
        let why = match error {
            Some(PortError::Changed { now }) if !unclear => self.theirs(change, step, now),
            Some(PortError::Offline) if !unclear && change.done.is_empty() => text::OFFLINE.into(),
            Some(error @ (PortError::NotSent(_) | PortError::Busy { .. })) => {
                return self.with_rest(&text::one_line(&error.to_string()), change, 0);
            }
            Some(error) if !unclear => text::one_line(&error.to_string()),
            _ => return self.unclear(change, step, error, checked),
        };
        if change.done.is_empty() {
            return why;
        }
        self.with_rest(&why, change, 0)
    }

    /// The story is somewhere else, where the check shows it. A move that an
    /// undo builds on may be missing because an undo before it was dropped, so
    /// that is nobody's fault.
    fn theirs(&self, change: &Change, step: &Step, now: &str) -> String {
        let was = match step {
            Step::Move { from, .. } => Some(from.name.clone()),
            Step::Rank { .. } => change
                .sent_from
                .as_ref()
                .map(|spot| spot.name(&self.board.list_name(spot.sprint))),
            Step::Sprint { .. } => None,
        };
        let why = step.keys().first().map(|key| match (step, was) {
            (Step::Move { from, .. }, _) if change.undoes.is_some() => {
                text::not_undoable(key, &from.name, now)
            }
            (_, Some(was)) => text::moved_between(key, &was, now),
            (_, None) => text::moved_by_someone(key, now),
        });
        text::one_line(&why.unwrap_or_default())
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
        let next = match step {
            _ if !checked => text::NOT_CHECKED,
            Step::Rank { .. } => text::RANK_CHECKED,
            _ => text::CHECKED,
        };
        let why = text::unclear(&target, error, step.is_divisible(), next);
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
            Step::Move { to, .. } => format!("to {}", to.name),
            Step::Rank { .. } => rank_place(step),
            Step::Sprint { sprint, .. } => {
                format!("to {}", self.board.list_name(*sprint))
            }
        };
        text::one_line(&format!("{} {place}", text::who(step.keys())))
    }

    pub fn forget_undo(&mut self, client: Uuid, id: u64) {
        if let Some(list) = self.undo.get_mut(&client) {
            list.retain(|undo| undo.id != id);
        }
    }

    pub fn forget_client(&mut self, client: Uuid) {
        self.undo.remove(&client);
        self.edits.forget_client(client);
        self.questions.retain(|(asked, _), _| *asked != client);
        let waiting = self.wishes.iter_mut().map(|wish| &mut wish.change);
        for change in self.changes.iter_mut().chain(waiting) {
            change.client = change.client.filter(|id| *id != client);
        }
    }
}

/// The end of a change of which every step is made, though Jira may have refused
/// some of the stories.
fn outcome_of(change: &Change) -> ActionOutcome {
    if change.refused.is_empty() {
        return ActionOutcome::Done(change.label.done.clone());
    }
    let refused = change.refused_keys();
    let moved = change.keys.iter().filter(|key| !refused.contains(key));
    let moved: Vec<StoryKey> = moved.cloned().collect();
    let mut why = text::refused(&change.refused);
    if !moved.is_empty() {
        let label = match change.undoes {
            Some(_) => Label::undo(&moved, &change.place),
            None => Label::new(&moved, &change.place),
        };
        why.extend([" ", &label.done]);
    }
    ActionOutcome::Failed(text::one_line(&why))
}

/// What the user has to decide or to fill in before the move can work.
fn question(error: &PortError, key: &StoryKey, to: &Target) -> Option<ActionOutcome> {
    match error {
        PortError::Choose(options) => Some(ActionOutcome::Choose {
            question: text::which_way(key, &to.name),
            options: options.clone(),
        }),
        PortError::NeedsFields(fields) => Some(ActionOutcome::NeedsFields(fields.clone())),
        _ => None,
    }
}
