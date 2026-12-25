//! Puts stories into a sprint, onto a board without sprints, or into the backlog.

mod compare;

use std::collections::{BTreeSet, HashMap};

use reqwest::Method;
use serde_json::{Value, json};

use self::compare::{Compared, Facts};
use super::client::NotDone;
use super::outline::Outline;
use super::own::Reordered;
use super::rank::with_place;
use super::writer::{Rounds, Writer};
use crate::clock::Moment;
use crate::domain::{IssueId, ON_BOARD, Story, StoryKey, ranked};
use crate::ports::{Moving, Place, PortError, Refusal, SprintMove, Unplanned};

/// The most stories that Jira moves with one request.
const BATCH: usize = 50;
/// After this many batches that failed for the same reason, the rest would too.
const MOST_SAME: usize = 3;

type List = Option<u64>;
/// Stories that Jira refused, and why.
type LeftOut = Vec<(IssueId, String)>;

/// How far a change has come.
struct Progress<'a> {
    /// The stories that are still to move, in order.
    queue: Vec<&'a Moving>,
    refused: Vec<Refusal>,
    has_moved: bool,
    /// Where Jira has the stories.
    facts: Facts,
    /// The order of the target. `None` until it was read.
    target: Option<Target>,
    /// How often this was asked for the next batch.
    rounds: Rounds,
    same: Option<Same>,
}

/// The sprint or the backlog where the stories go. It's read once for a plan.
/// If that has more than 50 stories, the later ones go behind a neighbor that
/// may have moved meanwhile.
struct Target {
    order: Vec<StoryKey>,
    /// The last one behind which Jira can rank something.
    last: Option<StoryKey>,
}

impl Target {
    /// `stories` are as the board shows them.
    fn of(stories: &[Story], sprint: List) -> Self {
        let order = ranked(stories, sprint);
        let is_sub_task = |key: &&StoryKey| {
            let mut stories = stories.iter();
            stories.any(|x| x.key == **key && x.sub_task_of.is_some())
        };
        let last = order.iter().rfind(|key| !is_sub_task(key)).cloned();
        Self { order, last }
    }
}

/// The last batches, which Jira refused as a whole and for the same reason.
struct Same {
    why: String,
    batches: usize,
    stories: usize,
}

/// What Jira said to a batch.
struct Reply {
    left_out: LeftOut,
    /// Whether the other stories are behind each other now.
    is_ranked: bool,
}

impl Writer<'_> {
    pub async fn set_sprint(&self, change: &SprintMove) -> Result<Vec<Refusal>, Unplanned> {
        // On the heap, since it lives through all of this.
        let outline = Box::new(self.limit.prepare(self.outline()).await?);
        if !outline.can_plan(change.to) {
            let text = if outline.has_sprints() {
                "This board has sprints now. Choose one in :backlog."
            } else {
                "This board has no sprints, so stories can't be planned here."
            };
            return Err(PortError::Refused(text.into()).into());
        }
        let mut progress = Progress {
            queue: change.stories.iter().collect(),
            refused: Vec::new(),
            has_moved: false,
            facts: Facts::default(),
            target: None,
            rounds: Rounds::default(),
            same: None,
        };
        while !progress.queue.is_empty() {
            let next = self.next_batch(&outline, change.to, &mut progress);
            if let Err(error) = next.await {
                let refused = progress.stopped_by(error)?;
                return Ok(in_order(refused, change));
            }
        }
        Ok(in_order(progress.refused, change))
    }

    /// Compares some stories with what Jira has now, and moves them. The queue
    /// keeps those that have to be compared again.
    async fn next_batch(
        &self,
        outline: &Outline,
        to: List,
        progress: &mut Progress<'_>,
    ) -> Result<(), PortError> {
        let next = progress.queue.iter().take(BATCH).copied();
        let next: Vec<&Moving> = next.collect();
        let reading = self.read_lists(outline, &next, to, &mut progress.facts);
        self.limit.prepare(reading).await?;
        let facts = &progress.facts;
        let target = progress.target.take().unwrap_or_else(|| {
            let stories = facts.stories(to);
            Target::of(&self.own.arrange(stories, self.now()), to)
        });
        // Jira can put stories only behind another one, so in an empty list the
        // first one goes ahead.
        let most = if target.last.is_some() { BATCH } else { 1 };
        let next = &next[..most.min(next.len())];
        let compared = self.compare_next(outline, next, to, progress).await?;
        let batch = compared.moving;
        let place = target.last.clone().map(Place::After);
        let result = |keys: Vec<StoryKey>| Reordered {
            sprint: to,
            keys,
            place: place.clone(),
            before: target.order.clone(),
        };
        if batch.is_empty() {
            progress.target = Some(target);
            return Ok(());
        }
        let body = json!({ "issues": ids(&batch) });
        let body = with_place(body, place.as_ref(), outline.rank_field);
        let sent = self.send_batch(&batch, to, compared.seen, &body).await;
        if sent.as_ref().is_err_and(is_unknown) {
            self.note_left(&batch, &progress.facts);
            // If Jira made it, the list will show that. If our plan got no
            // answer and Jira didn't make it, but someone else puts the same
            // story into the same list, we take that for our own change. The
            // board can then show the story at our place for up to 30 s.
            let keys = keys(&batch, &[]);
            self.own.note_order(&keys, result(keys.clone()), self.now());
        }
        let Some(reply) = sent? else {
            progress.target = Some(target);
            return progress.rounds.again();
        };
        progress.facts.are_outdated();
        let ranked = if reply.is_ranked {
            keys(&batch, &reply.left_out)
        } else {
            Vec::new()
        };
        let result = result(ranked.clone());
        progress.target = Some(Target {
            order: result.after(),
            last: ranked.last().cloned().or(target.last),
        });
        let refused = self.confirm(outline, reply.left_out, &batch, to, progress);
        let refused = refused.await;
        // Without an answer, any of them may have moved.
        let stayed = refused.as_ref().map_or(&[][..], Vec::as_slice);
        let is_out = |story: &&&Moving| stayed.iter().any(|(id, _)| *id == story.id);
        let gone: Vec<&Moving> = batch.iter().filter(|x| !is_out(x)).copied().collect();
        self.note_left(&gone, &progress.facts);
        let refused = refused?;
        self.own
            .note_order(&keys(&batch, &refused), result, self.now());
        progress.end_batch(&batch, &refused);
        Ok(())
    }

    /// Compares the next stories. The queue keeps those that can move, and the
    /// ones after them.
    async fn compare_next<'a>(
        &self,
        outline: &Outline,
        next: &[&'a Moving],
        to: List,
        progress: &mut Progress<'a>,
    ) -> Result<Compared<'a>, PortError> {
        let comparing = self.compare(outline, next, to, &mut progress.facts);
        let mut compared = self.limit.prepare(comparing).await?;
        progress
            .queue
            .splice(..compared.count, compared.movable.iter().copied());
        progress.refused.append(&mut compared.refused);
        Ok(compared)
    }

    /// Notes where the stories were. Their list can lag behind the board.
    fn note_left(&self, batch: &[&Moving], facts: &Facts) {
        let lists: BTreeSet<List> = batch.iter().map(|story| story.expected).collect();
        for from in lists {
            let list = facts.stories(from);
            let shown = self.own.arrange(list.clone(), self.now());
            for story in batch.iter().filter(|story| story.expected == from) {
                self.own.note_left(&story.key, &list, self.now());
                self.own.note_left(&story.key, &shown, self.now());
            }
        }
    }

    /// `None` if Jira didn't get it, because its turn came too late.
    async fn send_batch(
        &self,
        batch: &[&Moving],
        to: List,
        seen: Option<Moment>,
        body: &Value,
    ) -> Result<Option<Reply>, PortError> {
        let ids = ids(batch);
        let path = match to {
            Some(ON_BOARD) => format!("/rest/agile/1.0/board/{}/issue", self.board),
            Some(sprint) => format!("/rest/agile/1.0/sprint/{sprint}/issue"),
            None => format!("/rest/agile/1.0/backlog/{}/issue", self.board),
        };
        let sent = self.send(&ids, seen, (Method::POST, &path), body);
        match sent.await {
            Ok(None) => Ok(None),
            Ok(Some(answer)) => Ok(Some(Reply {
                left_out: self.left_out(&answer, &ids)?,
                is_ranked: true,
            })),
            Err(NotDone {
                status: Some(_),
                error: PortError::Refused(why),
            }) => Ok(Some(Reply {
                left_out: ids.into_iter().map(|id| (id, why.clone())).collect(),
                is_ranked: false,
            })),
            Err(failure) => Err(failure.error),
        }
    }

    /// Jira had a problem with some stories, or with their rank. Only another
    /// look tells which of them moved nevertheless. Returns the others.
    async fn confirm(
        &self,
        outline: &Outline,
        left_out: LeftOut,
        batch: &[&Moving],
        to: List,
        progress: &mut Progress<'_>,
    ) -> Result<LeftOut, PortError> {
        let Some((_, why)) = left_out.first().cloned() else {
            return Ok(left_out);
        };
        let ids = ids(batch);
        let look = self.limit.check(self.members(outline, to, &ids)).await;
        let there = match look {
            Some(Ok(members)) => members.stories(),
            Some(Err(failure)) if failure.status == Some(404) => Vec::new(),
            _ => return Err(PortError::Other(why)),
        };
        // The one behind which the next stories go may have left.
        progress.target = Some(Target::of(&there, to));
        let is_there = |id: &IssueId| there.iter().any(|story| story.id == *id);
        let missing = left_out.into_iter().filter(|(id, _)| !is_there(id));
        let missing: LeftOut = missing.collect();
        // A sprint shows all of its stories. The backlog leaves out those that
        // are done, for example. Without sprints, those are on the board.
        if to.is_some() || !outline.has_sprints() {
            return Ok(missing);
        }
        let sought = missing.iter().map(|(id, _)| id.clone());
        let sought = progress.facts.affordable(sought.collect());
        let found = self.limit.check(self.look_up_all(outline, sought)).await;
        let found = found.and_then(Result::ok).unwrap_or_default();
        let place = |id: &IssueId| found.get(id).and_then(|(found, _)| found.as_ref().ok());
        let (known, open): (LeftOut, LeftOut) =
            missing.into_iter().partition(|(id, _)| place(id).is_some());
        let stays = |(id, _): &(IssueId, String)| place(id).is_some_and(|x| !x.is_in(to));
        let refused: LeftOut = known.into_iter().filter(stays).collect();
        if let Some((_, why)) = open.into_iter().next() {
            progress.refused.extend(refusals(batch, &refused));
            return Err(PortError::Other(why));
        }
        Ok(refused)
    }
}

impl Progress<'_> {
    fn end_batch(&mut self, batch: &[&Moving], refused: &LeftOut) {
        self.queue.drain(..batch.len());
        self.rounds = Rounds::default();
        self.has_moved |= refused.len() < batch.len();
        self.refused.extend(refusals(batch, refused));
        let reason = refused.first().filter(|(_, first)| {
            refused.len() == batch.len() && refused.iter().all(|(_, why)| why == first)
        });
        let before = self.same.take();
        self.same = reason.map(|(_, why)| {
            let before = before.filter(|before| before.why == *why);
            let (batches, stories) = before.map_or((0, 0), |x| (x.batches, x.stories));
            Same {
                why: why.clone(),
                batches: batches + 1,
                stories: stories + refused.len(),
            }
        });
        let same = self.same.as_ref().filter(|same| same.batches == MOST_SAME);
        if let Some(Same { why, stories, .. }) = same {
            let is_all = !self.has_moved && self.refused.len() == *stories;
            let which = if is_all { "first" } else { "last" };
            let why =
                format!("Not tried, because Jira refused the {which} {stories} stories: {why}");
            self.refuse_the_rest(&why);
        }
    }

    fn refuse_the_rest(&mut self, why: &str) {
        let rest = self.queue.drain(..).map(|story| Refusal {
            key: story.key.clone(),
            why: why.into(),
        });
        self.refused.extend(rest);
    }

    /// The error is about the stories in the queue.
    fn stopped_by(mut self, error: PortError) -> Result<Vec<Refusal>, Unplanned> {
        if is_unknown(&error) || !self.has_moved {
            return Err(Unplanned {
                error,
                refused: self.refused,
            });
        }
        self.refuse_the_rest(&error.to_string());
        Ok(self.refused)
    }
}

/// Whether Jira may have made the change nevertheless.
fn is_unknown(error: &PortError) -> bool {
    matches!(error, PortError::NoAnswer(_) | PortError::Other(_))
}

fn ids(stories: &[&Moving]) -> Vec<IssueId> {
    stories.iter().map(|story| story.id.clone()).collect()
}

/// The keys of the stories that aren't left out.
fn keys(stories: &[&Moving], left_out: &[(IssueId, String)]) -> Vec<StoryKey> {
    let is_out = |story: &&&Moving| left_out.iter().any(|(id, _)| *id == story.id);
    let stories = stories.iter().filter(|story| !is_out(story));
    stories.map(|story| story.key.clone()).collect()
}

fn refusals(stories: &[&Moving], refused: &LeftOut) -> Vec<Refusal> {
    let refusal = |(id, why): &(IssueId, String)| {
        let story = stories.iter().find(|story| story.id == *id)?;
        let (key, why) = (story.key.clone(), why.clone());
        Some(Refusal { key, why })
    };
    refused.iter().filter_map(refusal).collect()
}

/// In the order that the user knows, whatever Jira refused first.
fn in_order(refused: Vec<Refusal>, change: &SprintMove) -> Vec<Refusal> {
    let places = change.stories.iter().zip(0..);
    let places: HashMap<_, usize> = places.map(|(story, at)| (&story.key, at)).collect();
    let mut refused = refused;
    refused.sort_by_key(|story| places.get(&story.key).copied());
    refused
}
