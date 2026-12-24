//! Makes the data of a fetch whole: every item once, and nothing missing.

use std::collections::{BTreeSet, HashSet};

use crate::domain::{BoardKind, IssueId, ON_BOARD, Story};
use crate::ports::{JiraData, Part};
use crate::store::Cached;

/// If a list changes while its pages are read, an item can be on two of them.
/// The later page was read later, so its copy stays.
pub fn once<T: Cached>(items: Vec<T>) -> Vec<T> {
    let mut known = HashSet::new();
    let items = items.into_iter().rev();
    let mut kept: Vec<T> = items.filter(|item| known.insert(item.cache_id())).collect();
    kept.reverse();
    kept
}

/// What the board has only from an older answer.
#[derive(Default)]
pub struct Unread {
    pub lists: BTreeSet<Option<u64>>,
    /// Stories of ours that no list had, so they must be in a missing one.
    pub stories: BTreeSet<IssueId>,
}

impl Unread {
    pub fn has(&self, story: &Story) -> bool {
        self.lists.contains(&story.sprint) || self.stories.contains(&story.id)
    }
}

/// Takes the missing parts from the board as it was, which has our own changes.
/// The copies that the client may send of them are older, so they only count for
/// what the board lacks. A story that is in another part by now stays there. One
/// of ours can be in a missing list, so it stays where it was, even if that
/// sprint is gone.
pub fn fill_in(
    mut data: JiraData,
    missing: &[Part],
    old: &JiraData,
    ours: &BTreeSet<IssueId>,
) -> (JiraData, Unread) {
    if missing.contains(&Part::Columns) && !old.columns.is_empty() {
        data.columns.clone_from(&old.columns);
    }
    if missing.contains(&Part::Sprints) && !old.sprints.is_empty() {
        data.sprints.clone_from(&old.sprints);
    }
    let is_there = |list: Option<u64>| {
        if list == Some(ON_BOARD) {
            return data.board == BoardKind::ColumnsAndBacklog;
        }
        let mut sprints = data.sprints.iter();
        list.is_none_or(|id| sprints.any(|sprint| sprint.id == id))
    };
    let lists = missing.iter().filter_map(|part| match part {
        Part::Stories(list) => Some(*list),
        Part::Columns | Part::Sprints => None,
    });
    let lists: BTreeSet<_> = lists.filter(|list| is_there(*list)).collect();
    if lists.is_empty() {
        return (data, Unread::default());
    }
    let had: HashSet<&IssueId> = old.stories.iter().map(|story| &story.id).collect();
    let is_copy = |story: &Story| lists.contains(&story.sprint) && had.contains(&story.id);
    let (copies, read): (Vec<_>, Vec<_>) = data.stories.into_iter().partition(is_copy);
    data.stories = read;
    let copies: HashSet<IssueId> = copies.into_iter().map(|story| story.id).collect();
    let known: HashSet<&IssueId> = data.stories.iter().map(|story| &story.id).collect();
    let is_kept = |story: &&Story| {
        let is_ours = ours.contains(&story.id) || copies.contains(&story.id);
        !known.contains(&story.id) && (lists.contains(&story.sprint) || is_ours)
    };
    let kept: Vec<Story> = old.stories.iter().filter(is_kept).cloned().collect();
    let homeless = kept.iter().filter(|story| !lists.contains(&story.sprint));
    let stories = homeless.map(|story| story.id.clone()).collect();
    data.stories.extend(kept);
    (data, Unread { lists, stories })
}
