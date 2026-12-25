//! What an AI wrote in a thread after it was resolved.
//!
//! GitHub leaves such a thread resolved and doesn't say since when it is. So only
//! somebody who remembers what was there before can tell.

use serde::{Deserialize, Serialize};

use super::{Cleanliness, Flaw, RemarkId, in_order, judged};
use crate::domain::{Pr, Remark, RemarkHead, Sha, Talk, Thread, ThreadHead, ThreadId};

/// A thread that is resolved, with all that this was about.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResolvedThread {
    pub id: ThreadId,
    /// What stood there when the user resolved it, or else when it was first read as
    /// resolved.
    pub remarks: Vec<RemarkId>,
    /// Whether GitHub has shown it as resolved. Before that, an older answer can still
    /// arrive and call it open.
    pub is_shown: bool,
}

impl ResolvedThread {
    fn has(&self, remark: &RemarkId) -> bool {
        self.remarks.contains(remark)
    }
}

impl Pr {
    /// The same with what was remembered of its threads, `None` if it is new.
    #[must_use]
    pub fn remembering(self, old: Option<&Self>) -> Self {
        let old = old.map_or(&[][..], |old| &old.resolved);
        let Some(remarks) = &self.remarks else {
            return Self {
                resolved: old.to_vec(),
                ..self
            };
        };
        let mut resolved = old.to_vec();
        for (_, thread) in in_threads(remarks) {
            if !thread.is_resolved {
                resolved.retain(|known| known.id != thread.id || !known.is_shown);
                continue;
            }
            match resolved.iter_mut().find(|known| known.id == thread.id) {
                Some(known) => known.is_shown = true,
                None => resolved.push(ResolvedThread {
                    id: thread.id.clone(),
                    remarks: all_in(remarks, &thread.id),
                    is_shown: true,
                }),
            }
        }
        Self { resolved, ..self }
    }

    /// The user has resolved this thread after they saw these remarks.
    pub fn resolve(&mut self, thread: &ThreadId, seen: &[RemarkId]) {
        self.reopen(thread);
        self.resolved.push(ResolvedThread {
            id: thread.clone(),
            remarks: seen.to_vec(),
            // What was read last can be from before, also if it calls it resolved.
            is_shown: false,
        });
    }

    /// Whether GitHub showed this thread as resolved, `None` if it wasn't read.
    pub fn is_resolved(&self, thread: &ThreadId) -> Option<bool> {
        let mut threads = in_threads(self.remarks.as_deref()?).map(|(_, thread)| thread);
        let known = threads.find(|known| known.id == *thread)?;
        Some(known.is_resolved)
    }

    pub fn reopen(&mut self, thread: &ThreadId) {
        self.resolved.retain(|known| known.id != *thread);
    }

    /// The remarks of an AI that came after their thread was resolved.
    pub fn later_remarks(&self) -> Vec<RemarkId> {
        let is_later = |(remark, thread): &(&RemarkHead, &ThreadHead)| {
            let mut known = self.resolved.iter().filter(|x| x.id == thread.id);
            thread.is_resolved && remark.from_ai && known.any(|known| !known.has(&remark.id))
        };
        let remarks = self.remarks.as_deref().unwrap_or_default();
        let later = in_threads(remarks).filter(is_later);
        later.map(|(remark, _)| remark.id.clone()).collect()
    }

    /// The same with those remarks open again. Call it on what was read from GitHub,
    /// before the user's own answers.
    #[must_use]
    pub fn with_later_remarks(self) -> Self {
        let later = self.later_remarks();
        if later.is_empty() {
            return self;
        }
        let remarks = self.remarks.into_iter().flatten().map(|remark| RemarkHead {
            open: remark.open || later.contains(&remark.id),
            ..remark
        });
        Self {
            remarks: Some(remarks.collect()),
            clean: self.clean.with_open(&self.head, &later),
            ..self
        }
    }
}

impl Cleanliness {
    /// The same with these remarks of an AI open.
    #[must_use]
    pub fn with_open(&self, head: &Sha, remarks: &[RemarkId]) -> Self {
        if remarks.is_empty() {
            return self.clone();
        }
        let open = remarks.iter().cloned().map(Flaw::OpenAiRemark);
        let flaws = self.flaws().iter().cloned().chain(open);
        judged(in_order(flaws), self.gaps().to_vec(), head)
    }
}

impl Talk {
    /// See [`Pr::with_later_remarks`].
    #[must_use]
    pub fn with_later_remarks(self, resolved: &[ResolvedThread]) -> Self {
        let with = |thread: Thread| {
            let known = resolved.iter().find(|known| known.id == thread.id);
            let Some(known) = known.filter(|_| thread.is_resolved) else {
                return thread;
            };
            let remarks = thread.remarks.into_iter().map(|remark| {
                if !remark.from_ai || known.has(&remark.id) {
                    return remark;
                }
                Remark {
                    answer: None,
                    open: true,
                    ..remark
                }
            });
            Thread {
                remarks: remarks.collect(),
                ..thread
            }
        };
        Self {
            threads: self.threads.into_iter().map(with).collect(),
            ..self
        }
    }
}

fn in_threads(remarks: &[RemarkHead]) -> impl Iterator<Item = (&RemarkHead, &ThreadHead)> {
    let remarks = remarks.iter();
    remarks.filter_map(|remark| Some((remark, remark.thread.as_ref()?)))
}

fn all_in(remarks: &[RemarkHead], thread: &ThreadId) -> Vec<RemarkId> {
    let its = in_threads(remarks).filter(|(_, its)| its.id == *thread);
    its.map(|(remark, _)| remark.id.clone()).collect()
}
