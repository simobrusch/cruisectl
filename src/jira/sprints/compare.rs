//! Compares stories with where they should still be.

use std::collections::{BTreeSet, HashMap, HashSet};

use super::List;
use crate::domain::{IssueId, Story, StoryKey};
use crate::jira::clock::Moment;
use crate::jira::cursor::few_at_once;
use crate::jira::outline::Outline;
use crate::jira::own::not_yet;
use crate::jira::places::{Members, Whereabouts};
use crate::jira::wire::ends_all;
use crate::jira::writer::Writer;
use crate::ports::{Moving, PortError, Refusal};

/// How many stories one change looks up. More take too many requests.
const MOST_LOOK_UPS: usize = 20;
/// How many of them before each request: what they tell gets old quickly.
const LOOK_UPS_AT_ONCE: usize = 6;

const STAYS: &str = "It's finished, so it stays on the board.";

/// Where stories are, or why Jira didn't tell.
type Places = HashMap<IssueId, Result<Whereabouts, PortError>>;

/// What is known about the stories of one change.
#[derive(Default)]
pub(super) struct Facts {
    /// The lists that were read, just as Jira sent them.
    lists: Vec<Members>,
    looked_up: Places,
    /// When the answers about single stories arrived.
    seen: HashMap<IssueId, Moment>,
    /// All stories that were ever looked up. To do so again is free.
    sought: HashSet<IssueId>,
}

impl Facts {
    /// A change went out, so all of this has to be asked again.
    pub fn are_outdated(&mut self) {
        self.lists.iter_mut().for_each(Members::is_outdated);
        self.looked_up.clear();
        self.seen.clear();
    }

    /// Of these stories, those that may be looked up.
    pub fn affordable(&mut self, ids: Vec<IssueId>) -> Vec<IssueId> {
        let mut may = |id: &IssueId| {
            if self.sought.len() < MOST_LOOK_UPS {
                self.sought.insert(id.clone());
            }
            self.sought.contains(id)
        };
        ids.into_iter().filter(|id| may(id)).collect()
    }

    fn list(&self, list: List) -> Option<&Members> {
        self.lists.iter().find(|x| x.sprint() == list)
    }

    pub fn stories(&self, list: List) -> Vec<Story> {
        self.list(list).map(Members::stories).unwrap_or_default()
    }

    /// When Jira told that the story is in the list where it should be.
    fn seen(&self, story: &Moving) -> Option<Moment> {
        let list = self.list(story.expected);
        let listed = list.filter(|list| list.has(&story.id));
        listed.map_or_else(
            || self.seen.get(&story.id).copied(),
            |list| list.seen(&story.id),
        )
    }

    /// Another list than the one where the story should be. What was read
    /// earlier doesn't count.
    fn other_list(
        &self,
        story: &Moving,
        is_fresh: impl Fn(Option<Moment>) -> bool,
    ) -> Option<List> {
        let others = self.lists.iter().filter(|x| x.sprint() != story.expected);
        let mut others = others.filter(|x| x.has(&story.id) && is_fresh(x.seen(&story.id)));
        let other = others.next().map(Members::sprint);
        other.or_else(|| {
            let seen = self.list(story.expected)?.seen_in_backlog(&story.id);
            is_fresh(seen).then_some(None)
        })
    }
}

pub(super) struct Compared<'a> {
    /// The stories that can move, in order.
    pub movable: Vec<&'a Moving>,
    /// The first of them, about which enough is known right now.
    pub moving: Vec<&'a Moving>,
    pub refused: Vec<Refusal>,
    /// How many of the stories this was about.
    pub count: usize,
    /// When Jira told where they are, at the earliest.
    pub seen: Option<Moment>,
}

impl Writer<'_> {
    /// Compares these stories, or as many of them as can be asked about in a
    /// short time. Their lists have been read.
    pub(super) async fn compare<'a>(
        &self,
        outline: &Outline,
        stories: &[&'a Moving],
        to: List,
        facts: &mut Facts,
    ) -> Result<Compared<'a>, PortError> {
        let count = self.look_up_some(outline, stories, facts).await?;

        let (mut movable, mut refused) = (Vec::new(), Vec::new());
        for story in &stories[..count] {
            let is_finished = || {
                let list = facts.list(story.expected);
                let found = list.and_then(|list| list.find(&story.id));
                to.is_none() && found.is_some_and(|found| outline.stays_on_board(found))
            };
            let why = self.why_not(outline, facts, story);
            if let Some(why) = why.or_else(|| is_finished().then(|| STAYS.into())) {
                let key = story.key.clone();
                refused.push(Refusal { key, why });
            } else if story.expected != to {
                movable.push(*story);
            }
        }
        // While the last ones were looked up, the first ones may have got old.
        let is_fresh = |story: &&&Moving| self.is_fresh(facts.seen(story));
        let fresh = movable.iter().take_while(is_fresh).count();
        let seen = movable[..fresh].iter().map(|story| facts.seen(story));
        let seen = seen.min().flatten();
        Ok(Compared {
            seen,
            refused,
            count,
            // Without any, the first one is asked about again.
            moving: movable[..fresh.max(1).min(movable.len())].to_vec(),
            movable,
        })
    }

    /// Reads the lists where the stories should be, unless what is known about
    /// them is fresh. The target is only read once: it just gives the place.
    pub(super) async fn read_lists(
        &self,
        outline: &Outline,
        stories: &[&Moving],
        to: List,
        facts: &mut Facts,
    ) -> Result<(), PortError> {
        let ids = super::ids(stories);
        let lists = stories.iter().map(|story| story.expected);
        let mut jobs = Vec::new();
        for list in lists.chain([to]).collect::<BTreeSet<List>>() {
            let known = facts.lists.iter().position(|x| x.sprint() == list);
            let Some(known) = known else {
                jobs.push((Members::empty(list), None));
                continue;
            };
            let here = stories
                .iter()
                .filter(|x| x.expected == list && x.expected != to);
            let here = here.filter(|x| facts.lists[known].has(&x.id));
            let old = here.filter(|x| !self.is_fresh(facts.lists[known].seen(&x.id)));
            let old: Vec<IssueId> = old.map(|story| story.id.clone()).collect();
            if !old.is_empty() {
                jobs.push((facts.lists.remove(known), Some(old)));
            }
        }
        few_at_once(
            jobs,
            |(before, old)| {
                let ids = &ids;
                async move {
                    let list = before.sprint();
                    let read = match old {
                        Some(old) => self.read_again(before, &old).await,
                        None => self.members(outline, list, ids).await,
                    };
                    match read {
                        // The sprint is gone, and so are its stories.
                        Err(failure) if failure.status == Some(404) && list != to => {
                            Ok(Members::empty(list))
                        }
                        read => Ok(read?),
                    }
                }
            },
            |members| {
                self.own.arrange(members.stories(), self.now());
                facts.lists.push(members);
                Ok(())
            },
        )
        .await
    }

    /// Looks up the stories that no list has. Returns how many of the stories
    /// can be judged now.
    async fn look_up_some(
        &self,
        outline: &Outline,
        stories: &[&Moving],
        facts: &mut Facts,
    ) -> Result<usize, PortError> {
        let is_listed = |story: &Moving| {
            let list = facts.list(story.expected);
            list.is_some_and(|list| list.has(&story.id))
                || facts
                    .other_list(story, |seen| self.is_fresh(seen))
                    .is_some()
        };
        let missing = stories.iter().filter(|story| !is_listed(story));
        let missing: Vec<IssueId> = missing.map(|story| story.id.clone()).collect();
        let mut missing = facts.affordable(missing);
        let next = missing.get(LOOK_UPS_AT_ONCE).cloned();
        missing.truncate(LOOK_UPS_AT_ONCE);
        missing.retain(|id| !self.is_fresh(facts.seen.get(id).copied()));
        let found = self.look_up_all(outline, missing).await?;
        for (id, (place, seen)) in found {
            facts.seen.insert(id.clone(), seen);
            facts.looked_up.insert(id, place);
        }
        let next = next.and_then(|next| stories.iter().position(|story| story.id == next));
        Ok(next.unwrap_or(stories.len()))
    }

    /// A story that can't be looked up says nothing about the others.
    pub(super) async fn look_up_all(
        &self,
        outline: &Outline,
        ids: Vec<IssueId>,
    ) -> Result<HashMap<IssueId, (Result<Whereabouts, PortError>, Moment)>, PortError> {
        let mut found = HashMap::new();
        few_at_once(
            ids,
            |id| async move {
                match self.look_up(outline, &id).await {
                    Err(error) if ends_all(&error) => Err(error),
                    result => Ok((id, (result, self.now()))),
                }
            },
            |(id, result)| {
                found.insert(id, result);
                Ok(())
            },
        )
        .await?;
        Ok(found)
    }

    /// Why this story has to stay where it is, if it does.
    fn why_not(&self, outline: &Outline, facts: &Facts, story: &Moving) -> Option<String> {
        let is_from_us = |list| self.own.has_left(&story.key, list, self.now());
        let was = outline.list_name(story.expected);
        let moved = |now: &str| format!("Someone else moved it from {was} to {now}.");
        let other = facts.other_list(story, |seen| self.is_fresh(seen));
        let list = facts.list(story.expected);
        if let Some(found) = list.and_then(|list| list.find(&story.id)) {
            let follows = found.sub_task_of.as_ref().map(follows);
            return follows.or_else(|| other.map(|_| not_yet(&story.key)));
        }
        match (other, facts.looked_up.get(&story.id)) {
            (Some(list), _) if is_from_us(list) => Some(not_yet(&story.key)),
            (Some(list), _) => Some(moved(&outline.list_name(list))),
            // The backlog leaves out stories that are done, for example.
            (None, Some(Ok(place))) if place.is_in(story.expected) => {
                place.sub_task_of.as_ref().map(follows)
            }
            (None, Some(Ok(place))) if place.is_from_us(self.own, &story.key, self.now()) => {
                Some(not_yet(&story.key))
            }
            (None, Some(Err(error))) => Some(error.to_string()),
            (None, place) => {
                let place = place.and_then(|place| place.as_ref().ok());
                let now = place.and_then(|place| place.elsewhere(story.expected));
                let gone = || format!("Jira's list of {was} doesn't show it any more.");
                Some(now.map_or_else(gone, moved))
            }
        }
    }
}

fn follows(parent: &StoryKey) -> String {
    format!("This is a sub-task and follows its story, so move {parent} instead.")
}
