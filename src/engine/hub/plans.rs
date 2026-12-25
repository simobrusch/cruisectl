//! What was read for a merge. The list of pull requests can be older or newer than that,
//! and a question before a merge must not be silent about what either of them knows.

use std::collections::HashMap;

use crate::domain::{MergePlan, Pr, PrId};

/// The last plan of each pull request, as GitHub told it.
#[derive(Default)]
pub struct Plans {
    known: HashMap<PrId, Read>,
    /// Goes up with each start and end of reading something.
    clock: u64,
    /// When the running or the last fetch of the list began, and when one was taken last.
    fetch: (u64, u64),
}

struct Read {
    plan: MergePlan,
    since: u64,
    until: u64,
    list: List,
}

/// What the list is, compared with a plan.
#[derive(Clone, Copy, PartialEq, Eq)]
enum List {
    Older,
    Newer,
    /// Both were read at the same time, or the list has not said anything new since.
    Unclear,
}

impl Plans {
    fn tick(&mut self) -> u64 {
        self.clock += 1;
        self.clock
    }

    /// They were read with another login.
    pub fn clear(&mut self) {
        self.known.clear();
    }

    pub fn begins(&mut self) -> u64 {
        self.tick()
    }

    pub fn keep(&mut self, id: &PrId, plan: &MergePlan, since: u64) {
        let until = self.tick();
        // A slow answer to an earlier question.
        if self.known.get(id).is_some_and(|known| known.since > since) {
            return;
        }
        let list = if self.fetch.1 > since {
            List::Unclear
        } else {
            List::Older
        };
        let plan = plan.clone();
        let read = Read {
            plan,
            since,
            until,
            list,
        };
        self.known.insert(id.clone(), read);
    }

    pub fn fetch_begins(&mut self) {
        self.fetch.0 = self.tick();
    }

    /// The pull requests that the answer to a fetch can make newer than their plans.
    pub fn before(&self, prs: &[Pr]) -> Vec<Pr> {
        let has_plan = |pr: &&Pr| self.known.contains_key(&pr.id);
        prs.iter().filter(has_plan).cloned().collect()
    }

    pub fn fetched(&mut self, before: &[Pr], prs: &[Pr]) {
        self.fetch.1 = self.tick();
        let began = self.fetch.0;
        self.known.retain(|id, read| {
            let Some(now) = prs.iter().find(|pr| pr.id == *id && pr.is_open()) else {
                return false;
            };
            let old = before.iter().find(|pr| pr.id == *id);
            let is_new = old.is_none_or(|old| {
                (&old.head, &old.clean, &old.merge) != (&now.head, &now.clean, &now.merge)
            });
            if is_new && began > read.until && now.is_read_whole() {
                read.list = List::Newer;
            } else if read.list == List::Older {
                read.list = List::Unclear;
            }
            true
        });
    }

    /// The plan for this pull request, and whether it stands for what the list says too.
    /// `None` if the list knows it better.
    pub fn of(&self, id: &PrId) -> Option<(&MergePlan, bool)> {
        let read = self.known.get(id)?;
        let is_alone = read.list == List::Older;
        (read.list != List::Newer).then_some((&read.plan, is_alone))
    }
}
