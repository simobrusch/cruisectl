//! Changes of different stories that Jira still must not get together, because
//! one of them needs the other one's result.

use super::board::Step;
use super::change::Change;
use super::state::State;
use super::text;
use super::wish::{Wish, end_all};
use crate::domain::{Spot, Story};

impl State {
    /// Whether these steps have to wait for a change that is on its way, or for
    /// one of the first `older` waiting ones.
    pub fn has_to_wait<'a>(
        &self,
        steps: impl IntoIterator<Item = &'a Step> + Clone,
        older: usize,
    ) -> bool {
        let steps: Vec<&Step> = steps.into_iter().collect();
        let waiting = self.wishes[..older].iter().map(|wish| &wish.change);
        let mut others = self.changes.iter().chain(waiting);
        others.any(|other| share_a_place(&steps, other)) || self.hides_a_place(&steps)
    }

    /// Drops what waits for this change, which got no answer. Jira seems to hang,
    /// so what goes to the same place would only wait for nothing as well.
    pub fn drop_after_silence(&mut self, change: &Change) {
        let dropped = self.take_place(change);
        for Wish { change, .. } in &dropped {
            self.log_action(&change.label, &text::not_sent_in_silence(&change.keys));
        }
        end_all(dropped, text::not_sent_in_silence);
    }

    /// Drops what waits for this change, of which nobody could see the outcome.
    /// What goes to the same place could end up somewhere else.
    pub fn drop_after_doubt(&mut self, change: &Change) {
        let dropped = self.take_place(change);
        self.end_unsent(dropped, text::not_sent_after);
    }

    fn take_place(&mut self, change: &Change) -> Vec<Wish> {
        self.take_after(&change.keys, |wish| {
            let steps: Vec<&Step> = wish.change.steps.iter().collect();
            share_a_place(&steps, change)
        })
    }

    /// The steps of a waiting change, now that its stories are free.
    pub fn steps_from_now(&self, wish: &Wish) -> Vec<Step> {
        if let Some(undo) = &wish.undo {
            // If there is no way back, that needs no waiting either.
            let way = undo.back.way_back(&self.board);
            return way.map(|way| way.steps).unwrap_or_default();
        }
        if wish.change.undoes.is_some() {
            return Vec::new();
        }
        vec![self.step(&wish.action, &self.board.stories).0]
    }

    /// A rank tells Jira where the story should still be, and one neighbor is
    /// enough for that. Whether these steps are what takes both away from a rank
    /// on its way, or whether what is on its way takes them from one of these.
    fn hides_a_place(&self, new: &[&Step]) -> bool {
        if new.iter().all(|step| matches!(step, Step::Move { .. })) {
            return false;
        }
        let stories = &self.board.stories;
        let running: Vec<Ranks> = self.changes.iter().map(Ranks::of).collect();
        let asked = Ranks {
            steps: new.to_vec(),
            is_answered: false,
            sent_from: None,
        };
        let hides_one_of = |at: usize| {
            let others = [steps_of(&running[..at]), steps_of(&running[at + 1..])].concat();
            let ranks = &running[at];
            let gone = ranks.lost_places(&others, stories);
            let with_new = ranks.lost_places(&[&others, new].concat(), stories);
            with_new.iter().any(|place| !gone.contains(place))
        };
        !asked.lost_places(&steps_of(&running), stories).is_empty()
            || (0..running.len()).any(hides_one_of)
    }
}

/// The steps of a change, to look at its ranks.
struct Ranks<'a> {
    steps: Vec<&'a Step>,
    /// Jira does not look at the first step any more.
    is_answered: bool,
    /// What the first step already told Jira. The board may be ahead of that.
    sent_from: Option<&'a Spot>,
}

fn steps_of<'a>(all: &[Ranks<'a>]) -> Vec<&'a Step> {
    all.iter().flat_map(|ranks| ranks.steps.clone()).collect()
}

impl<'a> Ranks<'a> {
    fn of(change: &'a Change) -> Self {
        Self {
            steps: change.steps.iter().collect(),
            is_answered: change.is_answered(),
            sent_from: change.sent_from.as_ref().filter(|_| change.is_on_its_way()),
        }
    }

    /// The numbers of the steps that find their story elsewhere if Jira makes
    /// the others first.
    fn lost_places(&self, others: &[&Step], stories: &[Story]) -> Vec<usize> {
        let mut lost = Vec::new();
        let mut before = stories.to_vec();
        let mut sent_from = self.sent_from.cloned();
        for (number, step) in self.steps.iter().enumerate() {
            if let Step::Rank { key, .. } = step
                && !(self.is_answered && number == 0)
                && let Some(told) = sent_from.take().or_else(|| Spot::of(&before, key))
            {
                let mut after = before.clone();
                for other in others {
                    other.apply(&mut after);
                }
                if !Spot::of(&after, key).is_some_and(|now| told.is_same_place(&now)) {
                    lost.push(number);
                }
            }
            step.apply(&mut before);
        }
        lost
    }
}

/// Whether two changes put stories into the same place, so that their order
/// depends on which one Jira makes first, or one needs the end of a list that
/// the other one changes.
fn share_a_place(steps: &[&Step], other: &Change) -> bool {
    let mut pairs = steps
        .iter()
        .flat_map(|step| other.steps.iter().map(move |other| (*step, other)));
    pairs.any(|(a, b)| is_same_target(a, b) || needs_the_end_of(a, b) || needs_the_end_of(b, a))
}

fn is_same_target(a: &Step, b: &Step) -> bool {
    match (a, b) {
        (
            Step::Rank { from, before, .. },
            Step::Rank {
                from: list,
                before: place,
                ..
            },
        ) => from == list && before == place,
        (Step::Sprint { sprint, .. }, Step::Sprint { sprint: other, .. }) => sprint == other,
        _ => false,
    }
}

/// Jira only knows "behind this story", so it has to be sure which one is last.
fn needs_the_end_of(rank: &Step, other: &Step) -> bool {
    let Step::Rank {
        from: list,
        before: None,
        ..
    } = rank
    else {
        return false;
    };
    match other {
        Step::Move { .. } => false,
        Step::Rank { from, .. } => from == list,
        Step::Sprint { from, sprint, .. } => sprint == list || from.contains(list),
    }
}
