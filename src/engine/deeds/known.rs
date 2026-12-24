//! What is known of the same deed from before. It is on disk before GitHub gets
//! the deed, so that also after a crash nobody sends it twice by mistake.

use std::collections::BTreeMap;

use jiff::{SignedDuration, Timestamp};

use super::Order;
use super::after::last_look;
use super::words::{End, label};
use crate::domain::{Cancelled, Deed, DeedId, Doubt, Ended, Made};
use crate::engine::state::State;
use crate::engine::text::{Label, one_line};
use crate::engine::trouble::Source;
use crate::ports::Sent;
use crate::store::{DeedState, SavedDeed, Store};

/// How long the user hears that the same was just done.
const JUST_NOW: SignedDuration = SignedDuration::from_mins(10);
/// Only the result of so new a try answers another wish for the same.
const SAME_TRY: SignedDuration = SignedDuration::from_mins(2);
/// How long the windows hear how a deed ended.
const TOLD: SignedDuration = SignedDuration::from_hours(24);
/// How long a settled deed is remembered.
const KEPT: SignedDuration = SignedDuration::from_hours(30 * 24);
/// So long GitHub is asked about a deed that it has taken. After that, only the
/// user can find out.
const PATIENCE: SignedDuration = SignedDuration::from_hours(24);

const SEEN: &str = "You saw it on GitHub.";
const NOT_SEEN: &str = "You didn't see it on GitHub.";

/// What became of the same deed before.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Past {
    /// Nothing that matters.
    None,
    Unclear,
    /// GitHub has it but isn't done.
    Taken,
    /// It was sent at this time, not long ago, and worked.
    JustMade(Timestamp),
    /// It was sent at this time, and only now it came out that it worked.
    Worked(Timestamp),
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

impl Before {
    /// Whether nobody knows about a try that is no answer to a new wish any more.
    pub fn is_old_doubt(&self, now: Timestamp) -> bool {
        let deed = self.0.as_ref();
        deed.is_some_and(|deed| is_open(deed) && !deed.is_same_try(now))
    }
}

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

    /// Since when that is known what is known now.
    pub fn since(&self, id: &DeedId) -> Timestamp {
        self.get(id)
            .map_or_else(Timestamp::now, |deed| deed.state_at)
    }

    pub fn past(&self, id: &DeedId, now: Timestamp) -> Past {
        let Some(deed) = self.get(id) else {
            return Past::None;
        };
        let is_new = |at: Timestamp| now.duration_since(at).abs() < JUST_NOW;
        match deed.state {
            // An older try that nobody follows any more.
            DeedState::OnItsWay | DeedState::Unclear => Past::Unclear,
            DeedState::Taken => Past::Taken,
            DeedState::Made if is_new(deed.sent_at) => Past::JustMade(deed.sent_at),
            DeedState::Made if is_new(deed.state_at) => Past::Worked(deed.sent_at),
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
            since: deed.state_at,
            is_taken: deed.state == DeedState::Taken,
        };
        let mut doubts: Vec<Doubt> = open.map(doubt).collect();
        doubts.sort_by_key(|doubt| std::cmp::Reverse(doubt.at));
        doubts
    }

    /// How those ended that were settled not long ago.
    pub fn ended(&self, now: Timestamp) -> Vec<Ended> {
        let deeds = self.deeds.values();
        let ended = deeds
            .filter(|deed| deed.state.is_settled() && now.duration_since(deed.state_at) < TOLD);
        let ended = ended.map(|deed| Ended {
            id: deed.id.clone(),
            since: deed.state_at,
            is_made: deed.state == DeedState::Made,
        });
        ended.collect()
    }

    /// The other login with which this was sent and nobody knows what became of it.
    pub fn doubtful_login(&self, me: Option<&str>, deed: &Deed) -> Option<String> {
        let mut others = self.deeds.values().filter(|saved| {
            let its = saved.me.as_deref();
            !saved.state.is_settled() && its != me && saved.id == DeedId::of(its, deed)
        });
        let name = others.next()?.name.clone();
        Some(name.unwrap_or_else(|| "somebody else".into()))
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

    /// Whether a new wish for the same can still mean this one.
    pub fn is_same_try(&self, now: Timestamp) -> bool {
        now.duration_since(self.sent_at).abs() < SAME_TRY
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
            name: self.name_of(order),
            deed: order.errand.deed.without_text(),
            what: label.what.clone(),
            target: label.target.clone().unwrap_or_default(),
            sent_at: at,
            // It may still be the first one that is found.
            given: first.and_then(|first| first.given.clone()),
            state: DeedState::OnItsWay,
            state_at: before.as_ref().map_or(at, |before| later(before, at)),
        };
        self.set_deed(deed);
        Before(before)
    }

    fn name_of(&self, order: &Order) -> Option<String> {
        let me = self.github.data.me.as_ref();
        let me = me.filter(|me| Some(&me.id) == order.me.as_ref())?;
        Some(one_line(&me.name))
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
            End::Made(_) | End::OneOf(_) => DeedState::Made,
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
            End::Made(_) | End::OneOf(_) => DeedState::Made,
            End::Absent(_) => DeedState::NotMade,
        };
        self.change_deed(&saved.id, state);
        true
    }

    /// The user has looked for the try of this time. Does nothing if that isn't the
    /// last one, or if it is just being sent again.
    pub fn settle_deed(&mut self, id: &DeedId, at: Timestamp, is_there: bool) {
        let saved = self.known.get(id);
        let saved = saved.filter(|deed| is_open(deed) && deed.sent_at == at);
        let Some(label) = saved.map(|deed| label(&deed.deed)) else {
            return;
        };
        if self.deeds.has(id) {
            return;
        }
        let (state, saw) = if is_there {
            (DeedState::Made, SEEN)
        } else {
            (DeedState::NotMade, NOT_SEEN)
        };
        self.change_deed(id, state);
        self.log_action(&label, saw);
    }

    pub fn is_made(&self, id: &DeedId) -> bool {
        let deed = self.known.get(id);
        deed.is_some_and(|deed| deed.state == DeedState::Made)
    }
}

fn at_state(deed: SavedDeed, state: DeedState, now: Timestamp) -> SavedDeed {
    SavedDeed {
        state,
        state_at: later(&deed, now),
        ..deed
    }
}

/// Now, but surely after the last change, whatever our clock does.
fn later(deed: &SavedDeed, now: Timestamp) -> Timestamp {
    let next = deed.state_at + SignedDuration::from_nanos(1);
    now.max(next)
}
