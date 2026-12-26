//! What follows when a conversation is turned: resolved, or opened again.
//!
//! GitHub's answer can get lost, readings can be late, and an AI or the user can go on
//! meanwhile. One rule covers all of that: the last turn that GitHub made counts, with
//! what the user had seen and said when it was sent. What came after that stays as it is,
//! and with it ends every doubt about an older turn.

use jiff::Timestamp;

use super::known::Known;
use super::words::End;
use crate::domain::{Deed, DeedId, Made, PrId, ThreadId};
use crate::engine::state::State;
use crate::ports::{GitHubFetched, GitHubPart};
use crate::store::{DeedState, SavedDeed};

/// Which conversation, and whether the user wanted it resolved.
fn turn(saved: &SavedDeed) -> Option<((&PrId, &ThreadId), bool)> {
    match &saved.deed {
        Deed::Resolve {
            pr,
            thread,
            resolved,
            ..
        } => Some(((pr, thread), *resolved)),
        _ => None,
    }
}

impl Known {
    /// The turns of which nobody knows whether GitHub made them.
    pub fn doubtful_turns(&self) -> Vec<SavedDeed> {
        let is_doubtful =
            |saved: &&SavedDeed| saved.state == DeedState::Unclear && turn(saved).is_some();
        self.all().filter(is_doubtful).cloned().collect()
    }

    /// Whether the user has wanted the same later, and that can still have worked.
    fn is_wanted_again(&self, saved: &SavedDeed) -> bool {
        self.all().any(|other| {
            !other.state.is_settled() && other.sent_at > saved.sent_at && turn(other) == turn(saved)
        })
    }

    /// The doubts about the same conversation from before this turn, oldest first.
    fn doubts_before(&self, last: &SavedDeed) -> Vec<SavedDeed> {
        let place = turn(last).map(|(place, _)| place);
        let is_before = |saved: &&SavedDeed| {
            saved.state == DeedState::Unclear
                && saved.sent_at < last.sent_at
                && turn(saved).map(|(place, _)| place) == place
        };
        let mut before: Vec<_> = self.all().filter(is_before).cloned().collect();
        before.sort_by_key(|saved| saved.sent_at);
        before
    }
}

impl State {
    /// GitHub was read after these had become doubtful. A conversation that is as the
    /// user wanted it counts as turned by them. If it was somebody else, too much is open
    /// then, and never too little.
    pub fn settle_turns(&mut self, doubtful: &[SavedDeed]) {
        for saved in doubtful {
            let Some(((pr, thread), resolved)) = turn(saved) else {
                continue;
            };
            let is_there = saved.me == self.github.me_now
                && self.github.is_resolved(pr, thread) == Some(resolved);
            if is_there && !self.known.is_wanted_again(saved) {
                self.note_found(saved, &saved.deed, &End::found(saved, Made::Done));
            }
        }
    }

    /// GitHub has made this, if it is a turn.
    pub fn turn_was_made(&mut self, id: &DeedId) {
        let Some(last) = self.known.get(id).cloned() else {
            return;
        };
        let Some((_, resolved)) = turn(&last) else {
            return;
        };
        for saved in self.known.doubts_before(&last) {
            // GitHub turns only what is the other way round. So one for the opposite had
            // worked by then, and one for the same hadn't.
            let has_worked = turn(&saved).is_some_and(|(_, wanted)| wanted != resolved);
            if has_worked {
                self.change_deed(&saved.id, DeedState::Made);
                self.follow_turn(&saved);
            } else {
                self.change_deed(&saved.id, DeedState::NotMade);
            }
        }
        self.follow_turn(&last);
    }

    /// What the user resolved, they had read until then. What they opened again is open,
    /// whatever they had said here before.
    fn follow_turn(&mut self, saved: &SavedDeed) {
        let Deed::Resolve {
            pr,
            thread,
            resolved,
            seen,
        } = &saved.deed
        else {
            return;
        };
        let seen: Vec<_> = seen.iter().map(|remark| remark.id.clone()).collect();
        self.github.turn_thread(pr, thread, *resolved, &seen);
        self.save_github();
        if *resolved {
            return;
        }
        // If it seems to come from later than now, our clock was set back, and nobody
        // knows when it was.
        let since = saved.sent_at..=Timestamp::now();
        let github = &self.github;
        let same = seen.iter().flat_map(|remark| github.same_as(pr, remark));
        for remark in same.collect::<Vec<_>>() {
            let said_at = self.github.answered_at(pr, &remark);
            if said_at.is_some_and(|at| !since.contains(&at)) {
                self.keep_answer(pr.clone(), remark, None);
            }
        }
    }
}

/// Whether this answer says how the pull request of the turn stands now.
pub fn is_told(fetched: &GitHubFetched, saved: &SavedDeed) -> bool {
    let Some(((id, _), _)) = turn(saved) else {
        return false;
    };
    match &fetched.data {
        Some(data) => data.prs.iter().any(|pr| pr.id == *id),
        None => !fetched.missing.contains(&GitHubPart::Prs(id.repo.clone())),
    }
}
