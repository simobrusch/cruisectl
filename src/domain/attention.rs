//! Which items need you, and in which order.

use std::collections::HashSet;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use index::Index;
use runs::{check_reasons, run_reasons};
pub use sessions::newest_sessions;
use sessions::{agents_working, stopped_sessions};
use works::{held_works, item_of_work, open_works, works_under_way, works_waiting};

use super::work::WorkId;
use super::{MergeState, Pr, PrId, Readiness, Review, Snapshot, Story, StoryKey, Verdict, checks};

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum ItemRef {
    Story(StoryKey),
    Pr(PrId),
    Run(u64),
    /// What an agent does with a story that the snapshot doesn't have.
    Work(WorkId),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkItem {
    pub item: ItemRef,
    pub reason: String,
    /// When the reason arose. `Timestamp::MAX` if it has no time of its own,
    /// which is the case for unclear stories, for the to-do list, and for a review
    /// if GitHub doesn't say when it was asked for.
    pub since: Timestamp,
}

/// Each item is in one of the groups at most.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkList {
    pub needs_you: Vec<WorkItem>,
    pub agents_working: Vec<WorkItem>,
    pub waiting: Vec<WorkItem>,
    pub todo: Vec<WorkItem>,
}

/// Sorts what concerns you into the groups of the start page.
pub fn work_list(s: &Snapshot) -> WorkList {
    let s = &Index::new(s);
    let mut taken = HashSet::new();
    // The order of the calls is the order of precedence between the groups.
    WorkList {
        needs_you: place(oldest_first(s, needs_you(s)), s, &mut taken),
        agents_working: place(oldest_first(s, working(s)), s, &mut taken),
        waiting: place(oldest_first(s, waiting(s)), s, &mut taken),
        todo: place(todo(s), s, &mut taken),
    }
}

/// Keeps the first entry of each item that is not in an earlier group and does
/// not belong to a done story of mine. While an agent still has the story, it stays.
fn place(ordered: Vec<WorkItem>, s: &Index, taken: &mut HashSet<ItemRef>) -> Vec<WorkItem> {
    let with_works: HashSet<ItemRef> = open_works(s).map(|work| item_of_work(s, work)).collect();
    ordered
        .into_iter()
        .filter(|w| {
            let story = story_of(s, &w.item);
            let is_over = story.is_some_and(|story| is_mine(s, story) && is_done(s, story));
            !is_over || with_works.contains(&w.item)
        })
        .filter(|w| taken.insert(w.item.clone()))
        .collect()
}

/// Oldest first; items of the same age go by rank.
fn oldest_first(s: &Index, mut items: Vec<WorkItem>) -> Vec<WorkItem> {
    items.sort_by_cached_key(|w| {
        let rank = story_of(s, &w.item).map_or(u32::MAX, |story| story.rank);
        (w.since, rank, w.item.clone())
    });
    items
}

fn needs_you(s: &Index) -> Vec<WorkItem> {
    let stopped = stopped_sessions(s);
    let prs = s.prs.iter().filter(|pr| pr.is_open());
    let comments = prs.clone().flat_map(|pr| open_comments(s, pr));
    let reviews = prs.filter_map(|pr| my_open_review(s, pr));
    let changes = my_turn_prs(s).flat_map(|(item, pr)| requested_changes(s, &item, pr));
    let conflicts = my_turn_prs(s).filter(|(_, pr)| pr.has_conflict());
    let conflicts = conflicts.map(|(item, pr)| work_item(item, "conflicts", pr.updated));
    let mut reasons: Vec<WorkItem> = stopped
        .chain(comments)
        .chain(reviews)
        .chain(changes)
        .chain(conflicts)
        .chain(run_reasons(s))
        .chain(check_reasons(s))
        .collect();
    // `ready to merge` gives way to every reason above, but not to `unclear`.
    let ready = ready_to_merge(s, &reasons);
    reasons.extend(ready);
    reasons.extend(unclear_stories(s));
    // Until the user answers, a work stands still, whatever else is there.
    let held = held_works(s);
    reasons.retain(|other| !held.iter().any(|work| work.item == other.item));
    reasons.extend(held);
    reasons
}

fn working(s: &Index) -> Vec<WorkItem> {
    [agents_working(s), works_under_way(s)].concat()
}

/// My open pull requests, which are mine to bring to an end.
fn followed_prs<'a>(s: &'a Index) -> impl Iterator<Item = (ItemRef, &'a Pr)> {
    s.prs
        .iter()
        .filter(|pr| pr.is_open() && s.is_me(&pr.author))
        .map(|pr| (item_of_pr(s, pr), pr))
}

/// Followed pull requests whose story no agent is working on. While one is, the
/// changes and the merge are the agent's turn.
fn my_turn_prs<'a>(s: &'a Index) -> impl Iterator<Item = (ItemRef, &'a Pr)> {
    followed_prs(s).filter(|(_, pr)| !pr.story.as_ref().is_some_and(|key| s.has_agent(key)))
}

fn requested_changes(s: &Index, item: &ItemRef, pr: &Pr) -> Vec<WorkItem> {
    pr.reviewers
        .iter()
        .filter(|r| r.verdict == Verdict::ChangesRequested && !s.is_me(&r.person))
        .map(|r| {
            let reason = format!("{} wants changes", r.person.name);
            work_item(item.clone(), reason, pr.updated)
        })
        .collect()
}

/// Whether nothing speaks against a merge: GitHub would do it, every check that
/// ran is fine, also one that isn't required, none is hidden from us, and nobody
/// still has to answer.
pub fn is_mergeable(pr: &Pr) -> bool {
    pr.is_open()
        && pr.merge == MergeState::Ready
        && !checks::has_open(&pr.checks)
        && !pr.clean.hides_checks()
        && !pr.reviewers.iter().any(|r| r.verdict == Verdict::Waiting)
}

/// Whether a colleague approved and nobody has another opinion. An AI is no colleague.
fn is_approved(pr: &Pr) -> bool {
    let has = |verdict| pr.reviewers.iter().any(|r| r.verdict == verdict);
    let is_by_colleague = |r: &Review| r.verdict == Verdict::Approved && r.ai.is_none();
    pr.reviewers.iter().any(is_by_colleague)
        && !has(Verdict::Waiting)
        && !has(Verdict::ChangesRequested)
}

/// Mergeable pull requests of items that need me for nothing else.
fn ready_to_merge(s: &Index, other_reasons: &[WorkItem]) -> Vec<WorkItem> {
    my_turn_prs(s)
        .filter(|(_, pr)| is_mergeable(pr))
        .filter(|(item, _)| !other_reasons.iter().any(|w| w.item == *item))
        .map(|(item, pr)| work_item(item, "ready to merge", pr.updated))
        .collect()
}

/// Remarks of colleagues on my pull request that still wait for an answer.
fn open_comments(s: &Index, pr: &Pr) -> Vec<WorkItem> {
    if !s.is_me(&pr.author) {
        return Vec::new();
    }
    if let Some(count) = pr.unread_threads() {
        let threads = if count == 1 { "thread" } else { "threads" };
        let reason = format!("{count} open {threads}");
        return vec![work_item(item_of_pr(s, pr), reason, pr.updated)];
    }
    let remarks = pr.remarks.iter().flatten();
    remarks
        .filter(|c| !c.from_ai && c.open && !s.is_me(&c.author))
        .map(|c| {
            let reason = format!("{} commented", c.author.name);
            work_item(item_of_pr(s, pr), reason, c.at)
        })
        .collect()
}

fn my_open_review(s: &Index, pr: &Pr) -> Option<WorkItem> {
    let review = pr
        .reviewers
        .iter()
        .find(|review| s.waits_for_my_review(review))?;
    Some(work_item(item_of_pr(s, pr), "your review", since(review)))
}

/// GitHub doesn't always tell when somebody was asked.
fn since(review: &Review) -> Timestamp {
    review.asked.unwrap_or(Timestamp::MAX)
}

fn unclear_stories(s: &Index) -> impl Iterator<Item = WorkItem> {
    my_stories(s)
        .filter(|story| is_unstarted(s, story) && is_up_next(s, story))
        .filter(|story| matches!(story.readiness, Readiness::Unclear(_)))
        .map(|story| story_item(story, "unclear"))
}

/// Followed pull requests with a reviewer who has not answered, and works that go on
/// by themselves later.
fn waiting(s: &Index) -> Vec<WorkItem> {
    let people = followed_prs(s).flat_map(|(item, pr)| {
        pr.reviewers
            .iter()
            .filter(|r| r.verdict == Verdict::Waiting)
            .map(move |r| {
                let reason = format!("waiting for {}", r.name());
                work_item(item.clone(), reason, since(r))
            })
    });
    people.chain(works_waiting(s)).collect()
}

/// Started stories and pull requests that nothing is happening on, then
/// unstarted stories by rank.
fn todo(s: &Index) -> Vec<WorkItem> {
    let mut stories: Vec<&Story> = my_stories(s).collect();
    stories.sort_by_key(|story| (story.rank, &story.key));
    let (unstarted, started): (Vec<_>, Vec<_>) = stories
        .into_iter()
        .partition(|story| is_unstarted(s, story));
    let idle = started.into_iter().map(|story| idle_story(s, story));
    let next = unstarted
        .into_iter()
        .filter(|story| is_up_next(s, story))
        .map(next_story);
    idle.chain(idle_own_prs(s)).chain(next).collect()
}

fn idle_story(s: &Index, story: &Story) -> WorkItem {
    let prs = s.prs_of(&story.key);
    let all_merged = prs.iter().any(|pr| pr.is_merged()) && !prs.iter().any(|pr| pr.is_open());
    let reason = if all_merged {
        "merged, not done yet"
    } else {
        "in progress"
    };
    story_item(story, reason)
}

fn idle_own_prs(s: &Index) -> Vec<WorkItem> {
    let mut items: Vec<WorkItem> = followed_prs(s)
        .filter(|(item, pr)| matches!(item, ItemRef::Pr(_)) && !is_with_agent(s, pr))
        .map(|(item, _)| work_item(item, "in progress", Timestamp::MAX))
        .collect();
    items.sort_by(|a, b| a.item.cmp(&b.item));
    items
}

/// Whether an agent has the story of a judged pull request, which then needs no
/// entry of its own.
fn is_with_agent(s: &Index, pr: &Pr) -> bool {
    let changes = pr
        .reviewers
        .iter()
        .any(|r| r.verdict == Verdict::ChangesRequested);
    (changes || is_approved(pr)) && pr.story.as_ref().is_some_and(|key| s.has_agent(key))
}

/// Whether an unstarted story belongs to the sprint at hand. Without an active
/// sprint every story does, and on a board without sprints what isn't in its
/// backlog.
fn is_up_next(s: &Index, story: &Story) -> bool {
    if !s.board.has_sprints() {
        return !s.is_in_backlog(story);
    }
    let mut active = s.sprints.iter().filter(|x| x.active).peekable();
    active.peek().is_none() || active.any(|x| Some(x.id) == story.sprint)
}

fn next_story(story: &Story) -> WorkItem {
    let reason = match story.readiness {
        Readiness::Ready => "ready",
        Readiness::TooBig(_) => "too big",
        Readiness::Unknown | Readiness::Unclear(_) => "",
    };
    story_item(story, reason)
}

fn my_stories<'a>(s: &'a Index) -> impl Iterator<Item = &'a Story> {
    s.stories.iter().filter(|story| is_mine(s, story))
}

fn is_mine(s: &Index, story: &Story) -> bool {
    story.assignee.as_ref().is_some_and(|a| s.is_me(a))
}

/// Whether nobody has begun with the story, so that it is in the first column
/// with a status or in the one of the backlog.
pub fn is_unstarted(s: &Snapshot, story: &Story) -> bool {
    // Without columns no story is started.
    s.first_column().is_none_or(|first| {
        let column = s.column_of(story);
        let is_first = column.is_some() && [Some(first), s.backlog_column()].contains(&column);
        is_first && !is_done(s, story)
    })
}

/// Whether the story is in the last column with a status.
pub fn is_done(s: &Snapshot, story: &Story) -> bool {
    s.done_column()
        .is_some_and(|done| s.column_of(story) == Some(done))
}

/// A pull request is shown as its story, if the snapshot has that story. My own
/// one on a story that is not mine is shown as itself.
fn item_of_pr(s: &Index, pr: &Pr) -> ItemRef {
    match pr.story.as_ref().and_then(|key| s.story(key)) {
        Some(story) if is_mine(s, story) || !s.is_me(&pr.author) => {
            ItemRef::Story(story.key.clone())
        }
        _ => ItemRef::Pr(pr.id.clone()),
    }
}

fn story_of<'a>(s: &Index<'a>, item: &ItemRef) -> Option<&'a Story> {
    match item {
        ItemRef::Story(key) => s.story(key),
        ItemRef::Pr(_) | ItemRef::Run(_) | ItemRef::Work(_) => None,
    }
}

fn story_item(story: &Story, reason: &str) -> WorkItem {
    let item = ItemRef::Story(story.key.clone());
    work_item(item, reason, Timestamp::MAX)
}

fn work_item(item: ItemRef, reason: impl Into<String>, since: Timestamp) -> WorkItem {
    WorkItem {
        item,
        reason: reason.into(),
        since,
    }
}

mod index;
mod runs;
mod sessions;
mod works;

#[cfg(test)]
mod follow_up_tests;
#[cfg(test)]
mod ownership_tests;
#[cfg(test)]
mod placement_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod turn_tests;
#[cfg(test)]
mod work_tests;
