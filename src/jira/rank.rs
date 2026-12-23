//! Gives a story another place in its list.

use std::slice;

use reqwest::Method;
use serde_json::{Value, json};

use super::clock::Moment;
use super::outline::Outline;
use super::own::{Explained, Reordered, not_yet};
use super::places::Members;
use super::writer::{Rounds, Writer};
use crate::domain::{IssueId, Spot, Story, StoryKey, ranked};
use crate::ports::{Place, PortError, RankMove};

const RANK: &str = "/rest/agile/1.0/issue/rank";

/// Where to put the story, in words of Jira.
struct Plan {
    place: Place,
    /// What this makes of the list.
    result: Reordered,
    /// When the pages with the story and its neighbors arrived. The last story
    /// of a page has its neighbor on the next one, so if each page takes more
    /// than a second, it can't be ranked.
    seen: Option<Moment>,
    /// The story and its neighbors.
    around: Vec<IssueId>,
}

impl Writer<'_> {
    pub async fn rank(&self, change: &RankMove) -> Result<(), PortError> {
        let ids = slice::from_ref(&change.id);
        let outline = self.limit.prepare(self.outline()).await?;
        let reading = async { Ok(self.members(&outline, change.expected.sprint, ids).await?) };
        let mut list = self.limit.prepare(reading).await?;
        let mut rounds = Rounds::default();
        let (answer, result) = loop {
            let planning = self.plan_rank(&outline, change, &list);
            let Some(plan) = self.limit.prepare(planning).await? else {
                return Ok(());
            };
            let body = json!({ "issues": ids });
            let body = with_place(body, Some(&plan.place), outline.rank_field);
            let sent = self.send(ids, plan.seen, (Method::PUT, RANK), &body);
            if let Some(answer) = sent.await.map_err(|failure| failure.error)? {
                break (answer, plan.result);
            }
            rounds.again()?;
            let reading = async { Ok(self.read_again(list, &plan.around).await?) };
            list = self.limit.prepare(reading).await?;
        };
        if let Some((_, why)) = self.left_out(&answer, ids)?.into_iter().next() {
            return Err(PortError::Refused(why));
        }
        let moved = slice::from_ref(&change.key);
        self.own.note_order(moved, result, self.now());
        Ok(())
    }

    /// `None` if the story has its place already.
    async fn plan_rank(
        &self,
        outline: &Outline,
        change: &RankMove,
        members: &Members,
    ) -> Result<Option<Plan>, PortError> {
        let sprint = change.expected.sprint;
        let list = outline.list_name(sprint);
        let raw = members.stories();
        let Some(at) = raw.iter().position(|story| story.id == change.id) else {
            return Err(self.not_in_list(outline, change, &list).await?);
        };
        let key = &raw[at].key;
        if let Some(parent) = &raw[at].sub_task_of {
            return Err(PortError::Refused(format!(
                "{key} is a sub-task and follows its story, so rank {parent} instead."
            )));
        }
        let explained = self.own.explain(key, &change.expected, &raw, self.now());
        let around = raw[at.saturating_sub(1)..].iter().take(2 + at.min(1));
        let around: Vec<IssueId> = around.map(|story| story.id.clone()).collect();
        // The places of the others are as the board shows them.
        let mut stories = self.own.arrange(raw.clone(), self.now());
        match explained {
            Explained::Yes => {}
            Explained::No => {
                let now = Spot::of(&raw, key).unwrap_or_default().name(&list);
                return Err(PortError::Changed { now });
            }
            Explained::Unsure => {
                return Err(PortError::NotYet(not_yet(key)));
            }
        }
        stories.sort_by_key(|story| story.rank);
        let Some(place) = place_now(&stories, key, &change.place)? else {
            return Ok(None);
        };
        // The picture can have our own order although someone else changed it.
        let is_there_in =
            |list: &[Story]| is_there(&Spot::of(list, key).unwrap_or_default(), &place);
        if is_there_in(&stories) && is_there_in(&raw) {
            return Ok(None);
        }
        let seen = around.iter().map(|id| members.seen(id)).min().flatten();
        let place = beside_a_story(&stories, key, &place);
        Ok(place.map(|place| Plan {
            result: Reordered {
                sprint,
                keys: vec![key.clone()],
                place: Some(place.clone()),
                before: ranked(&stories, sprint),
            },
            place,
            seen,
            around,
        }))
    }

    async fn not_in_list(
        &self,
        outline: &Outline,
        change: &RankMove,
        list: &str,
    ) -> Result<PortError, PortError> {
        let now = self.look_up(outline, &change.id).await?;
        if now.is_from_us(self.own, &change.key, self.now()) {
            return Ok(PortError::NotYet(not_yet(&change.key)));
        }
        if let Some(now) = now.elsewhere(change.expected.sprint) {
            return Ok(PortError::Changed { now: now.into() });
        }
        let key = &change.key;
        let text = format!("Jira's list of {list} doesn't show {key}, so it can't be ranked.");
        Ok(PortError::Refused(text))
    }
}

/// The place, if its neighbor is still in the list. The end is behind the story
/// that is last now, whichever was last before. `None` if there is no other.
fn place_now(stories: &[Story], key: &StoryKey, place: &Place) -> Result<Option<Place>, PortError> {
    let (Place::Before(other) | Place::After(other)) = place;
    if other == key {
        return Ok(None);
    }
    if stories.iter().any(|story| story.key == *other) {
        return Ok(Some(place.clone()));
    }
    if let Place::Before(_) = place {
        let text = format!("{other} is in another list.");
        return Err(PortError::Refused(text));
    }
    let last = stories.iter().rfind(|story| story.key != *key);
    Ok(last.map(|story| Place::After(story.key.clone())))
}

/// Whether the story of this spot is right beside the other one already.
pub(super) fn is_there(spot: &Spot, place: &Place) -> bool {
    match place {
        Place::Before(other) => spot.next.as_ref() == Some(other),
        Place::After(other) => spot.previous.as_ref() == Some(other),
    }
}

/// The same place, but next to a story: Jira ranks nothing beside a sub-task.
/// `None` if there is no other story.
fn beside_a_story(stories: &[Story], key: &StoryKey, place: &Place) -> Option<Place> {
    let others: Vec<&Story> = stories.iter().filter(|story| story.key != *key).collect();
    let (Place::Before(other) | Place::After(other)) = place;
    let at = others.iter().position(|story| story.key == *other)?;
    if others[at].sub_task_of.is_none() {
        return Some(place.clone());
    }
    let is_story = |story: &&&Story| story.sub_task_of.is_none();
    let before = others[..at].iter().rfind(is_story);
    let before = before.map(|story| Place::After(story.key.clone()));
    before.or_else(|| {
        let after = others[at..].iter().find(is_story)?;
        Some(Place::Before(after.key.clone()))
    })
}

/// Adds where the stories go. Without a place, Jira decides.
pub(super) fn with_place(body: Value, place: Option<&Place>, rank_field: Option<u64>) -> Value {
    let mut body = body;
    match place {
        Some(Place::Before(key)) => body["rankBeforeIssue"] = json!(key),
        Some(Place::After(key)) => body["rankAfterIssue"] = json!(key),
        None => return body,
    }
    if let Some(field) = rank_field {
        body["rankCustomFieldId"] = json!(field);
    }
    body
}
