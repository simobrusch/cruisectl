//! A snapshot, prepared for looking things up. With many stories, searching the
//! lists again and again would take too long.

use std::collections::{HashMap, HashSet};
use std::ops::Deref;

use super::newest_sessions;
use super::works::open_works;
use crate::domain::{Pr, RunIndex, Snapshot, Story, StoryKey};

#[expect(
    clippy::struct_field_names,
    reason = "`runs` would hide the runs of the snapshot"
)]
pub(super) struct Index<'a> {
    snapshot: &'a Snapshot,
    stories: HashMap<&'a StoryKey, &'a Story>,
    prs: HashMap<&'a StoryKey, Vec<&'a Pr>>,
    /// The stories that agents are working on.
    with_agent: HashSet<&'a StoryKey>,
    pub run_index: RunIndex<'a>,
}

impl<'a> Index<'a> {
    pub fn new(snapshot: &'a Snapshot) -> Self {
        let mut prs: HashMap<_, Vec<_>> = HashMap::new();
        for pr in &snapshot.prs {
            if let Some(key) = &pr.story {
                prs.entry(key).or_default().push(pr);
            }
        }
        let working = newest_sessions(snapshot).filter(|x| x.state.is_active());
        let working = working.map(|session| &session.story);
        let works = open_works(snapshot).filter(|work| work.is_under_way());
        let with_agent = working.chain(works.map(|work| &work.story));
        // Should a key come twice, its first story wins.
        let stories = snapshot.stories.iter().rev().map(|x| (&x.key, x));
        Self {
            snapshot,
            stories: stories.collect(),
            prs,
            with_agent: with_agent.collect(),
            run_index: RunIndex::new(snapshot),
        }
    }

    pub fn story(&self, key: &StoryKey) -> Option<&'a Story> {
        self.stories.get(key).copied()
    }

    pub fn prs_of(&self, key: &StoryKey) -> &[&'a Pr] {
        self.prs.get(key).map_or(&[], Vec::as_slice)
    }

    /// Whether an agent is working on the story.
    pub fn has_agent(&self, key: &StoryKey) -> bool {
        self.with_agent.contains(key)
    }
}

impl Deref for Index<'_> {
    type Target = Snapshot;

    fn deref(&self) -> &Snapshot {
        self.snapshot
    }
}
