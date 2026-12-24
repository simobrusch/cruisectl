//! What is known of the same deed from before. It is on disk before GitHub gets
//! the deed, so that also after a crash nobody sends it twice by mistake.

use std::collections::BTreeMap;

use jiff::{SignedDuration, Timestamp};

use super::Order;
use super::after::last_look;
use super::words::End;
use crate::domain::{Cancelled, Deed, DeedId, Doubt, Made};
use crate::engine::state::State;
use crate::engine::text::Label;
use crate::engine::trouble::Source;
use crate::ports::Sent;
use crate::store::{DeedState, SavedDeed, Store};

/// How long the user hears that the same was just done.
const JUST_NOW: SignedDuration = SignedDuration::from_mins(10);
/// How long a settled deed is remembered.
const KEPT: SignedDuration = SignedDuration::from_hours(30 * 24);
/// So long GitHub is asked about a deed that it has taken. After that, only the
/// user can find out.
const PATIENCE: SignedDuration = SignedDuration::from_hours(24);

/// What became of the same deed before.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Past {
    /// Nothing that matters.
    None,
    Unclear,
    /// GitHub has it but isn't done.
    Taken,
    /// It worked at this time, not long ago.
    JustMade(Timestamp),
}

impl Past {
    /// Whether a look at GitHub may tell more.
    pub fn is_open(self) -> bool {
        matches!(self, Self::Unclear | Self::Taken)
    }
}

/// What was known before a try, for when that isn't sent after all.
#[derive(Clone)]
pub struct Before(Option<SavedDeed>);

#[derive(Default)]
pub struct Known {
    deeds: BTreeMap<DeedId, SavedDeed>,
    /// What the disk may lack, `None` for those that have to go.
    unsaved: BTreeMap<DeedId, Option<SavedDeed>>,
}

impl Known {
    pub fn get(&self, id: &DeedId) -> Option<&SavedDeed> {
        self.deeds.get(id)
    }

    pub fn past(&self, id: &DeedId, now: Timestamp) -> Past {
        let Some(deed) = self.get(id) else {
            return Past::None;
        };
        match deed.state {
            // An older try that nobody follows any more.
            DeedState::OnItsWay | DeedState::Unclear => Past::Unclear,
            DeedState::Taken => Past::Taken,
            DeedState::Made if now.duration_since(deed.state_at).abs() < JUST_NOW => {
                Past::JustMade(deed.state_at)
            }
            DeedState::Made | DeedState::NotMade => Past::None,
        }
    }

    /// Newest first.
    pub fn doubts(&self) -> Vec<Doubt> {
        let open = self.deeds.values().filter(|deed| is_open(deed));
        let doubt = |deed: &SavedDeed| Doubt {
            id: deed.id.clone(),
            at: deed.sent_at,
            what: deed.what.clone(),
            target: deed.target.clone(),
            is_taken: deed.state == DeedState::Taken,
        };
        let mut doubts: Vec<Doubt> = open.map(doubt).collect();
        doubts.sort_by_key(|doubt| std::cmp::Reverse(doubt.at));
        doubts
    }

    pub fn cancelled(&self) -> Vec<Cancelled> {
        let made = self.deeds.values();
        let made = made.filter(|deed| deed.state == DeedState::Made);
        let cancelled = made.filter_map(|saved| match &saved.deed {
            Deed::Cancel {
                repo,
                run,
                attempt,
                force: false,
            } => Some(Cancelled {
                repo: repo.clone(),
                run: *run,
                attempt: *attempt,
                at: saved.state_at,
            }),
            _ => None,
        });
        cancelled.collect()
    }

    /// What GitHub has taken from this person and may have made by now, the oldest
    /// first.
    pub fn taken_from(&self, me: Option<&str>) -> Vec<SavedDeed> {
        let deeds = self.deeds.values();
        let taken = deeds.filter(|deed| deed.state == DeedState::Taken && deed.me.as_deref() == me);
        let mut taken: Vec<SavedDeed> = taken.cloned().collect();
        taken.sort_by_key(|deed| deed.sent_at);
        taken
    }
}

fn is_open(deed: &SavedDeed) -> bool {
    matches!(deed.state, DeedState::Unclear | DeedState::Taken)
}

impl SavedDeed {
    pub fn sent(&self) -> Sent {
        Sent {
            since: self.since,
            id: self.given.clone(),
        }
    }

    /// Whether it was sent so long ago that GitHub would show it by now.
    pub fn is_shown_by(&self, now: Timestamp) -> bool {
        let passed = now.duration_since(self.sent_at);
        passed.unsigned_abs() >= last_look(&self.deed)
    }
}

impl State {
    pub fn load_deeds(&mut self) {
        let deeds = self.loaded(Source::SavedDeeds, self.store.deeds());
        self.known.deeds = deeds.into_iter().map(|x| (x.id.clone(), x)).collect();
        let cut_off = self.known.deeds.values();
        let cut_off = cut_off.filter(|deed| deed.state == DeedState::OnItsWay);
        let cut_off: Vec<SavedDeed> = cut_off.cloned().collect();
        let now = Timestamp::now();
        for deed in cut_off {
            self.set_deed(at_state(deed, DeedState::Unclear, now));
        }
        self.forget_old_deeds(now);
    }

    fn forget_old_deeds(&mut self, now: Timestamp) {
        let deeds = self.known.deeds.values();
        let old = deeds
            .filter(|deed| deed.state.is_settled() && now.duration_since(deed.state_at) > KEPT);
        let old: Vec<DeedId> = old.map(|deed| deed.id.clone()).collect();
        for id in old {
            self.drop_deed(&id);
        }
    }

    fn set_deed(&mut self, deed: SavedDeed) {
        let id = deed.id.clone();
        self.known.unsaved.insert(id.clone(), Some(deed.clone()));
        self.known.deeds.insert(id, deed);
        self.save_deeds();
    }

    fn drop_deed(&mut self, id: &DeedId) {
        self.known.deeds.remove(id);
        self.known.unsaved.insert(id.clone(), None);
        self.save_deeds();
    }

    /// A new save replaces one that still waits, so it needs all that is unsaved.
    fn save_deeds(&mut self) {
        let all = self.known.unsaved.clone();
        let save = move |store: &mut Store| {
            all.iter().try_for_each(|(id, deed)| match deed {
                Some(deed) => store.save_deed(deed),
                None => store.delete_deed(id),
            })
        };
        self.store
            .save(Source::SavedDeeds, "what was sent to GitHub", save);
    }

    pub fn deeds_are_saved(&mut self) {
        self.known.unsaved.clear();
    }

    /// Writes down that the deed is sent now. `since` is GitHub's time. A second try
    /// is looked for since the first one, because either may have worked.
    pub fn begin_deed_at(
        &mut self,
        order: &Order,
        label: &Label,
        at: Timestamp,
        since: Option<Timestamp>,
    ) -> Before {
        self.forget_old_deeds(at);
        let id = order.id();
        let before = self.known.deeds.get(&id).cloned();
        let first = before.as_ref().filter(|deed| is_open(deed));
        let deed = SavedDeed {
            since: first.map_or(since, |first| first.since),
            id,
            me: order.me.clone(),
            deed: order.errand.deed.without_text(),
            what: label.what.clone(),
            target: label.target.clone().unwrap_or_default(),
            sent_at: at,
            given: None,
            state: DeedState::OnItsWay,
            state_at: at,
        };
        self.set_deed(deed);
        Before(before)
    }

    /// It surely wasn't sent, which says nothing about an earlier try.
    pub fn undo_deed(&mut self, id: &DeedId, before: Before) {
        match before.0 {
            Some(before) => self.set_deed(before),
            None => self.drop_deed(id),
        }
    }

    /// Notes how the deed ended, if it was sent.
    pub fn end_deed(&mut self, id: &DeedId, before: Before, end: &End) {
        let state = match end {
            End::Not(_) => return self.undo_deed(id, before),
            End::Absent(_) => DeedState::NotMade,
            End::Unclear => DeedState::Unclear,
            End::Made(Made::Pending(given)) => {
                if let Some(given) = given {
                    self.name_deed(id, given);
                }
                DeedState::Taken
            }
            End::Made(_) => DeedState::Made,
        };
        self.change_deed(id, state);
    }

    fn name_deed(&mut self, id: &DeedId, given: &str) {
        if let Some(deed) = self.known.deeds.get_mut(id) {
            deed.given = Some(given.into());
        }
    }

    pub fn change_deed(&mut self, id: &DeedId, state: DeedState) {
        if let Some(deed) = self.known.get(id).cloned() {
            self.set_deed(at_state(deed, state, Timestamp::now()));
        }
    }

    /// What a later look has found. Returns whether that settles the deed, or its
    /// state changed since the look began.
    pub fn found(&mut self, saved: &SavedDeed, end: &End) -> bool {
        if self.known.get(&saved.id) != Some(saved) {
            return false;
        }
        let is_over = Timestamp::now().duration_since(saved.sent_at) > PATIENCE;
        let state = match end {
            End::Made(Made::Pending(given)) if !is_over => {
                if saved.state == DeedState::Unclear {
                    if let Some(given) = given {
                        self.name_deed(&saved.id, given);
                    }
                    self.change_deed(&saved.id, DeedState::Taken);
                }
                return false;
            }
            End::Made(Made::Pending(_)) | End::Unclear | End::Not(_) => {
                if saved.state == DeedState::Taken && is_over {
                    self.change_deed(&saved.id, DeedState::Unclear);
                }
                return false;
            }
            End::Made(_) => DeedState::Made,
            End::Absent(_) => DeedState::NotMade,
        };
        self.change_deed(&saved.id, state);
        true
    }

    /// The user is done with it, unless it is just being sent again.
    pub fn settle_deed(&mut self, id: &DeedId) {
        let is_open = self.known.get(id).is_some_and(is_open);
        if is_open && !self.deeds.has(id) {
            self.drop_deed(id);
        }
    }
}

fn at_state(deed: SavedDeed, state: DeedState, now: Timestamp) -> SavedDeed {
    SavedDeed {
        state,
        state_at: now,
        ..deed
    }
}
