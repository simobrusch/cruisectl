//! The stories as we know them from Jira's lists, and what to ask next.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use serde_json::Value;

use super::reading::BATCH;
use super::stories::{is_epic, key, story};
use super::wire::issue_id;
use crate::clock::Moment;
use crate::domain::sprint_name::{id_if_needed, in_text};
use crate::domain::{IssueId, ON_BOARD, Sprint, Story};

/// Now and then everything is read again, in case we missed something.
const FULL_EVERY: Duration = Duration::from_secs(45 * 60);
/// If Jira refuses single stories, their list is read in full instead. If it
/// always does, that must not happen with every fetch.
const STAND_IN_EVERY: Duration = Duration::from_secs(60 * 60);
/// How late Jira's index can be. Jira also counts whole minutes only.
const OVERLAP: u64 = 5;
/// A larger list would make every fetch and every screen slow.
const MOST_STORIES: usize = 10_000;

/// One of the lists that make up a board.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Source {
    Sprint(u64),
    Backlog,
    /// All stories of a board without sprints.
    Board,
    /// The same, but those that its backlog has too are not on the board.
    BesideBacklog,
}

impl Source {
    /// Whether epics are listed like stories. Jira's sprints and backlog leave
    /// them out, but a board can show them as cards.
    pub fn has_epics(self) -> bool {
        self == Self::Board
    }

    /// The sprint of its stories, or `None` for the backlog. A board that is one
    /// single list counts as a backlog.
    pub fn list(self) -> Option<u64> {
        match self {
            Self::Sprint(id) => Some(id),
            Self::BesideBacklog => Some(ON_BOARD),
            Self::Backlog | Self::Board => None,
        }
    }
}

/// How to read a list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Mode {
    Full,
    /// Only stories that changed in the last minutes.
    Changed(u64),
    /// Only the IDs of all stories.
    Ids,
}

#[derive(Clone, Debug)]
pub(super) struct List {
    pub source: Source,
    /// In rank order.
    ids: Vec<IssueId>,
    /// When its stories were last read, all of them or the changed ones.
    read: Option<Moment>,
    full: Option<Moment>,
    /// Whether it's longer than what we know of it.
    pub cut: bool,
    /// Whether it was read in full by a fetch that failed or was given up.
    is_ahead: bool,
    /// When it was last read in full because single stories were refused.
    stood_in: Option<Moment>,
}

impl List {
    pub fn new(source: Source) -> Self {
        Self {
            source,
            ids: Vec::new(),
            read: None,
            full: None,
            cut: false,
            is_ahead: false,
            stood_in: None,
        }
    }

    pub fn has(&self, id: &IssueId) -> bool {
        self.ids.contains(id)
    }

    pub fn was_read(&self) -> bool {
        self.read.is_some()
    }

    /// The next reading has to be a full one.
    pub fn forget(&mut self) {
        self.full = None;
    }

    /// The caller has got what was read.
    pub fn is_told(&mut self) {
        self.is_ahead = false;
    }

    /// Whether it may be read in full because single stories were refused.
    /// Then it may not again for a while.
    pub fn may_stand_in(&mut self, now: Moment) -> bool {
        let may = self
            .stood_in
            .is_none_or(|at| now.since(at) >= STAND_IN_EVERY);
        if may {
            self.stood_in = Some(now);
        }
        may
    }

    pub fn mode(&self, now: Moment, whole: bool) -> Mode {
        let (Some(read), Some(full)) = (self.read, self.full) else {
            return Mode::Full;
        };
        let minutes = now.since(read).as_secs() / 60 + OVERLAP;
        let is_old = now.since(full) >= FULL_EVERY || minutes > FULL_EVERY.as_secs() / 60;
        if is_old || (whole && !self.is_ahead) {
            Mode::Full
        } else {
            Mode::Changed(minutes)
        }
    }
}

/// How far a list was read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Extent {
    Complete,
    /// Jira has more.
    Cut,
    /// Something went wrong on the way.
    Failed,
}

/// The stories by ID. The lists say which of them are on the board.
#[derive(Default)]
pub(super) struct Known {
    stories: HashMap<IssueId, Story>,
    /// Which of them are epics.
    epics: HashSet<IssueId>,
    /// Jira left out their keys.
    keyless: HashSet<IssueId>,
    /// Whether the log says that some stories have no ID.
    has_told_of_odd: bool,
}

impl Known {
    /// Keeps what is told about these stories and returns their IDs in order.
    /// A story that is there twice counts once.
    pub fn learn(&mut self, items: &[Value], estimate: Option<&str>) -> Vec<IssueId> {
        let mut ids = Vec::new();
        for item in items {
            let Some(mut story) = story(item, estimate) else {
                self.tell_of_odd();
                continue;
            };
            let id = story.id.clone();
            if key(item).is_some() {
                self.keyless.remove(&id);
            } else if let Some(old) = self.stories.get(&id) {
                story.key = old.key.clone();
            } else {
                self.keyless.insert(id.clone());
            }
            if is_epic(item) {
                self.epics.insert(id.clone());
            } else {
                self.epics.remove(&id);
            }
            self.stories.insert(id.clone(), story);
            ids.push(id);
        }
        unique(ids.into_iter())
    }

    /// Once is enough: the same stories come again with every fetch.
    fn tell_of_odd(&mut self) {
        if !self.has_told_of_odd {
            self.has_told_of_odd = true;
            tracing::warn!("a story from Jira has no usable ID and is left out");
        }
    }

    /// Takes in a full reading. If it's incomplete, the stories that were
    /// there before stay behind those that were read.
    pub fn take_full(
        &mut self,
        list: &mut List,
        items: &[Value],
        estimate: Option<&str>,
        (extent, at): (Extent, Moment),
    ) {
        let ids = self.learn(items, estimate);
        if extent == Extent::Complete {
            list.ids = ids;
        } else {
            list.ids = unique(ids.into_iter().chain(list.ids.drain(..)));
        }
        if extent != Extent::Failed {
            (list.read, list.full) = (Some(at), Some(at));
            list.is_ahead = true;
            list.cut = extent == Extent::Cut;
        }
    }

    /// Takes in changed stories. Returns whether one of them is new in the
    /// list, so that its place is unknown.
    pub fn take_changed(
        &mut self,
        list: &mut List,
        items: &[Value],
        estimate: Option<&str>,
        (extent, at): (Extent, Moment),
    ) -> bool {
        let ids = self.learn(items, estimate);
        if extent != Extent::Failed {
            list.read = Some(at);
        }
        // In a list that is cut, it may be one of those we left out.
        !list.cut && ids.iter().any(|id| !list.ids.contains(id))
    }

    /// Takes in the IDs of all stories. A list that was too long keeps those
    /// we know and grows by a few that are still to be read.
    pub fn take_ids(&mut self, list: &mut List, items: &[Value], extent: Extent) {
        // A part of the IDs can't tell which stories are gone.
        if extent == Extent::Failed {
            return;
        }
        for item in items {
            let Some(id) = issue_id(item) else {
                self.tell_of_odd();
                continue;
            };
            if let (Some(story), Some(key)) = (self.stories.get_mut(&id), key(item)) {
                story.key = key;
                self.keyless.remove(&id);
            }
        }
        let is_cut = extent == Extent::Cut;
        let old = list.ids.drain(..).filter(|_| is_cut);
        let mut ids = unique(items.iter().filter_map(issue_id).chain(old));
        if is_cut || list.cut {
            let all = ids.len();
            let known = ids.iter().filter(|id| self.stories.contains_key(id));
            let mut room = MOST_STORIES.saturating_sub(known.count()).min(BATCH);
            ids.retain(|id| {
                let is_known = self.stories.contains_key(id);
                let fits = is_known || room > 0;
                room -= usize::from(fits && !is_known);
                fits
            });
            list.cut = is_cut || ids.len() < all;
        }
        list.ids = ids;
    }

    /// The stories of a list about which nothing is known but their IDs.
    pub fn unknown(&self, list: &List) -> Vec<IssueId> {
        let ids = list.ids.iter();
        let unknown = ids.filter(|id| !self.stories.contains_key(id));
        unknown.cloned().collect()
    }

    pub fn keyless(&self) -> Vec<IssueId> {
        self.keyless.iter().cloned().collect()
    }

    /// The stories of all lists, and forgets all others. One that moved while
    /// the lists were read can be in two of them; those that could be read,
    /// for which `is_fresh` is true, know better. Only the backlog tells which
    /// stories of a whole board are not on it.
    pub fn stories(&mut self, lists: &[List], is_fresh: impl Fn(Source) -> bool) -> Vec<Story> {
        let (fresh, old): (Vec<_>, Vec<_>) = lists.iter().partition(|x| is_fresh(x.source));
        let mut home = HashMap::new();
        let lists_by_trust = fresh.into_iter().chain(old);
        let (whole, sure): (Vec<_>, Vec<_>) =
            lists_by_trust.partition(|x| x.source == Source::BesideBacklog);
        for list in sure.into_iter().chain(whole) {
            for id in &list.ids {
                home.entry(id).or_insert(list.source);
            }
        }
        let ids = lists.iter().flat_map(|list| {
            let is_shown = |id: &&IssueId| {
                let is_hidden = !list.source.has_epics() && self.epics.contains(id);
                home[id] == list.source && !is_hidden
            };
            list.ids.iter().filter(is_shown).map(|id| (id, list.source))
        });
        let stories = ids.filter_map(|(id, source)| {
            let sprint = source.list();
            let story = self.stories.get(id)?.clone();
            Some(Story { sprint, ..story })
        });
        let stories = (0..).zip(stories);
        let stories: Vec<Story> = stories
            .map(|(rank, story)| Story { rank, ..story })
            .collect();
        self.stories.retain(|id, _| home.contains_key(id));
        self.epics.retain(|id| home.contains_key(id));
        self.keyless.retain(|id| home.contains_key(id));
        stories
    }
}

/// Whether a story is in two of these lists. It moved while they were read, so
/// one of them is old. A whole board and its backlog may share stories.
pub(super) fn have_doubt(lists: &[&List]) -> bool {
    let mut seen = HashSet::new();
    let mut ids = lists.iter().flat_map(|list| &list.ids);
    let is_whole = |list: &&List| matches!(list.source, Source::Board | Source::BesideBacklog);
    let share = lists.iter().any(is_whole);
    !share && ids.any(|id| !seen.insert(id))
}

/// The stories that are in none of these lists.
pub(super) fn lost<'a>(lists: &[List], stories: impl Iterator<Item = &'a Story>) -> Vec<IssueId> {
    let there: HashSet<&IssueId> = lists.iter().flat_map(|list| &list.ids).collect();
    let ids = stories.map(|story| &story.id);
    ids.filter(|id| !there.contains(id)).cloned().collect()
}

fn unique(ids: impl Iterator<Item = IssueId>) -> Vec<IssueId> {
    let mut seen = HashSet::new();
    ids.filter(|id| seen.insert(id.clone())).collect()
}

/// How a problem calls a list.
pub(super) fn name(source: Source, sprints: &[Sprint]) -> String {
    let Source::Sprint(id) = source else {
        let is_backlog = source == Source::Backlog;
        let name = if is_backlog { "backlog" } else { "board" };
        return format!("the {name}");
    };
    let sprint = sprints.iter().find(|sprint| sprint.id == id);
    sprint.map_or_else(
        || format!("sprint {id}"),
        |x| {
            let name = format!("\"{}\"", x.name);
            in_text(&name, id_if_needed(sprints, id, &x.name).as_deref())
        },
    )
}
