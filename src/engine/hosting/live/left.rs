//! Takes over what agents in terminals left when the engine ended before it could.

use std::collections::HashSet;

use super::follow::not_taken;
use crate::domain::work::{WorkId, WorkPlace};
use crate::engine::Engine;
use crate::engine::hosting::Host;
use crate::engine::works::Book;
use crate::store::Program;

const NO_WORKS: &str = "The database can't be read";

impl Engine {
    /// Only once after the start. It starts no agent.
    pub(in crate::engine::hosting) async fn take_over_left(&self, host: &Host) {
        let Some(live) = &host.live else {
            return;
        };
        let left = self.lock().own.left_by_engines();
        if left.is_empty() {
            return;
        }
        let works = self.book().works().await;
        let mut seen = HashSet::new();
        for session in left {
            let Program::Agent { story, repo, .. } = session.program else {
                continue;
            };
            // The newest session of a folder comes first.
            if !seen.insert(session.folder.clone()) {
                continue;
            }
            // One of them could be at work in the same folder.
            let Ok(works) = &works else {
                self.change(|state| state.note(session.id, vec![not_taken(NO_WORKS)]));
                continue;
            };
            let branch = live.folders.branch_at(&repo, &session.folder).await;
            let branch = match branch {
                Ok(Some(branch)) => branch,
                Ok(None) => continue,
                Err(failure) => {
                    self.change(|state| state.note(session.id, vec![not_taken(&failure.why)]));
                    continue;
                }
            };
            let mut items = works.items.iter().map(|saved| &saved.work);
            let has_work = items.any(|work| {
                let is_same = work.repo.eq_ignore_ascii_case(&repo) && work.branch == branch;
                is_same && !work.phase.is_over()
            });
            let claim = live.taken.claim(&repo, &branch).filter(|_| !has_work);
            let Some(_claim) = claim else {
                continue;
            };
            let work = WorkPlace {
                id: WorkId(session.id),
                story,
                repo,
                branch,
            };
            match live.folders.take_over(&work).await {
                Ok(Some(what)) => self.change(|state| state.note(session.id, vec![what])),
                Ok(None) => {}
                Err(failure) => {
                    self.change(|state| state.note(session.id, vec![not_taken(&failure.why)]));
                }
            }
        }
    }
}
