//! Finds out whether we overwrote what the colleague did.

use super::world::{List, Raw, World, in_list, spot};
use super::*;
use crate::domain::Spot;

impl World {
    /// Whether a list showed a change of the colleague that the user doesn't
    /// know about, although we ranked the story.
    pub(super) fn overwritten(
        &self,
        key: &StoryKey,
        list: List,
        expected: &Spot,
        raw: &Raw,
    ) -> Result<(), String> {
        let place = spot(&ranked(&raw.stories, list), list, key).expect("a spot");
        let (_, from) = raw.from.iter().find(|(other, _)| other == key).expect("it");
        let touched = |at: &usize| self.events[*at].keys.contains(key);
        // A list from before our last change is a plain lag.
        let ours_after =
            (from + 1..self.events.len()).any(|at| touched(&at) && self.events[at].is_ours);
        let theirs = (1..=*from).rev().find(touched).filter(|_| !ours_after);
        let theirs = theirs.filter(|at| !self.events[*at].is_ours);
        // One neighbor may have moved, so this is the place that the user saw.
        let is_seen = |theirs: &usize| {
            // One that we moved after the colleague came along with the story, if
            // the user doesn't know about their change.
            let mut known = self.known.iter();
            let is_known = known.any(|(other, at)| other == key && at >= theirs);
            let came_along = |other: &StoryKey| {
                let mut later = self.events[theirs + 1..].iter();
                !is_known && later.any(|event| event.is_ours && event.keys.contains(other))
            };
            let same = |one: &Option<StoryKey>, other: &Option<StoryKey>| {
                one == other && !one.as_ref().is_some_and(came_along)
            };
            *expected == place
                || same(&expected.previous, &place.previous)
                || same(&expected.next, &place.next)
        };
        let Some(theirs) = theirs.filter(|at| !is_seen(at)) else {
            return Ok(());
        };
        let place_in = |at: usize| spot(&in_list(&self.orders[at], list), list, key);
        let mut before = (1..theirs).rev().filter(touched);
        let ours = before.find(|at| self.events[*at].is_ours);
        let is_like = |plan: &Reordered| {
            let made = spot(&plan.after(), plan.sprint, key);
            plan.keys.contains(key) && made.is_some_and(|x| x.is_same_place(&place))
        };
        // Accepted: it looks like a plan of ours that got no answer.
        if self.unmade.iter().any(is_like) {
            return Ok(());
        }
        if let Some(ours) = ours {
            // The colleague put it where we did, in truth or as far as we knew.
            // We may have moved or planned its neighbors after that.
            let mut made = self.made.iter().filter(|(at, _)| *at == ours);
            let mut places = (ours..theirs).filter(|at| self.events[*at].is_ours);
            let without_planned = |change: &Reordered| {
                let later = self
                    .made
                    .iter()
                    .filter(|(at, plan)| (ours + 1..theirs).contains(at) && plan.sprint != list);
                let planned: Vec<&StoryKey> = later.flat_map(|(_, plan)| &plan.keys).collect();
                let mut left = change.after();
                left.retain(|other| other == key || !planned.contains(&other));
                spot(&left, list, key).is_some_and(|x| x.is_same_place(&place))
            };
            if places.any(|at| place_in(at).is_some_and(|x| x.is_same_place(&place)))
                || made.any(|(_, change)| is_like(change) || without_planned(change))
            {
                return Ok(());
            }
            // Accepted: before any list has shown our change, the colleague puts
            // the story where it was before that, among the stories that are
            // still there. But not where it was before one of our changes that a
            // list has shown.
            let is_known = |change: &usize| {
                let next = (change + 1..=theirs).find(touched).unwrap_or(theirs);
                let made = place_in(*change);
                let shows = |at: usize| {
                    let place = place_in(at);
                    made.as_ref()
                        .is_some_and(|x| place.is_some_and(|y| x.is_same_place(&y)))
                };
                let mut seen = self.seen.iter();
                seen.any(|(other, at)| other == key && (*change..next).contains(at) && shows(*at))
            };
            let mut known = (1..ours).rev().filter(touched);
            let known = known.find(|at| self.events[*at].is_ours && is_known(at));
            let mut old = known.unwrap_or(0)..ours;
            let now = ranked(&raw.stories, list);
            let is_old = |at: usize| {
                let (mut then, mut now) = (in_list(&self.orders[at], list), now.clone());
                then.retain(|key| now.contains(key));
                now.retain(|key| then.contains(key));
                then.contains(key) && spot(&then, list, key) == spot(&now, list, key)
            };
            if !is_known(&ours) && old.any(is_old) {
                return Ok(());
            }
        }
        Err(format!(
            "{key} in {list:?}: expected {expected:?}, but it was at {place:?}"
        ))
    }
}
