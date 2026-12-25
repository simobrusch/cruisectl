//! What is known of the same deed from before. It is on disk before GitHub gets
//! the deed, so that also after a crash nobody sends it twice by mistake.

use std::collections::BTreeMap;

use jiff::{SignedDuration, Timestamp};

use super::Order;
use super::words::{End, label, result};
use crate::domain::{
    Cancelled, Deed, DeedId, Doubt, Ended, Errand, LineRemark, Made, PrId, SentNote,
};
use crate::engine::state::State;
use crate::engine::text::{Label, one_line};
use crate::engine::trouble::Source;
use crate::store::{DeedState, SavedDeed, Store};

/// How long the user hears that the same was just done.
const JUST_NOW: SignedDuration = SignedDuration::from_mins(10);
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
    /// One of several tries worked, not long ago, and nobody can tell which.
    OneWorked,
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
    /// In which turn GitHub was asked last about what it has taken.
    asked: BTreeMap<DeedId, u64>,
    turns: u64,
}

impl Known {
    pub fn get(&self, id: &DeedId) -> Option<&SavedDeed> {
        self.deeds.get(id)
    }

    pub fn all(&self) -> impl Iterator<Item = &SavedDeed> {
        self.deeds.values()
    }

    /// Since when that is known what is known now.
    pub fn since(&self, id: &DeedId) -> Timestamp {
        self.get(id)
            .map_or_else(Timestamp::now, |deed| deed.state_at)
    }

    /// `now`, or a moment after what is known if our clock was set back since.
    pub fn time_after(&self, id: &DeedId, now: Timestamp) -> Timestamp {
        self.get(id).map_or(now, |deed| later(deed, now))
    }

    pub fn past(&self, id: &DeedId, now: Timestamp) -> Past {
        let Some(deed) = self.get(id) else {
            return Past::None;
        };
        let is_new = |at: Timestamp| now.duration_since(at).abs() < JUST_NOW;
        let is_told = is_new(deed.sent_at) || is_new(deed.state_at);
        match deed.state {
            // An older try that nobody follows any more.
            DeedState::OnItsWay | DeedState::Unclear => Past::Unclear,
            DeedState::Taken => Past::Taken,
            DeedState::Made if is_told && deed.has_older_try() => Past::OneWorked,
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

    /// Whether nobody knows what became of another review of this pull request.
    pub fn has_doubtful_review(&self, id: &DeedId, pr: &PrId) -> bool {
        let is_of_it = |deed: &Deed| matches!(deed, Deed::Review { pr: its, .. } if its == pr);
        let mut deeds = self.deeds.values();
        deeds.any(|saved| !saved.state.is_settled() && saved.id != *id && is_of_it(&saved.deed))
    }

    /// Whether this note, with just this text, surely went out with a review.
    pub fn has_sent(&self, note: &LineRemark) -> bool {
        let sent = note.as_sent();
        let mut made = self.deeds.values();
        !note.id.is_nil()
            && made.any(|saved| saved.state == DeedState::Made && saved.notes.contains(&sent))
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

    /// So many of those that GitHub has taken from this person and may have made by
    /// now. First come those that waited longest to be looked for, or some that
    /// stay open would hide the others.
    pub fn next_taken_from(&mut self, me: Option<&str>, most: usize) -> Vec<SavedDeed> {
        let deeds = self.deeds.values();
        let taken = deeds.filter(|deed| deed.state == DeedState::Taken && deed.me.as_deref() == me);
        let mut taken: Vec<SavedDeed> = taken.cloned().collect();
        taken.sort_by_key(|deed| (self.asked.get(&deed.id).copied(), deed.sent_at));
        self.turns += 1;
        // Those that aren't open any more need no turn.
        self.asked
            .retain(|id, _| taken.iter().any(|deed| deed.id == *id));
        taken.truncate(most);
        let turn = taken.iter().map(|deed| (deed.id.clone(), self.turns));
        self.asked.extend(turn);
        taken
    }
}

fn is_open(deed: &SavedDeed) -> bool {
    matches!(deed.state, DeedState::Unclear | DeedState::Taken)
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
        let state_at = self.known.time_after(&id, at);
        let deed = SavedDeed {
            since: first.map_or(since, |first| first.since),
            id,
            me: order.me.clone(),
            name: self.name_of(order),
            deed: order.errand.deed.without_text(),
            notes: notes_of(&order.errand),
            what: label.what.clone(),
            target: label.target.clone().unwrap_or_default(),
            sent_at: at,
            first_sent_at: first.map_or(at, |first| first.first_sent_at),
            // It may still be the first one that is found.
            given: first.and_then(|first| first.given.clone()),
            is_given_earlier: first.is_some_and(|first| first.given.is_some()),
            state: DeedState::OnItsWay,
            state_at,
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
            End::Made(_) => return self.is_made_by_last(id),
            End::OneOf(_) => DeedState::Made,
        };
        self.change_deed(id, state);
    }

    /// The last try did it, or one that is as good as that.
    fn is_made_by_last(&mut self, id: &DeedId) {
        if let Some(deed) = self.known.deeds.get_mut(id) {
            deed.first_sent_at = deed.sent_at;
        }
        self.change_deed(id, DeedState::Made);
    }

    /// GitHub has answered the last try with this name, so what it says about that
    /// is about this try. It can be the name of an earlier one too.
    pub fn name_last_try(&mut self, id: &DeedId, given: &str) {
        if let Some(deed) = self.known.get(id).cloned() {
            self.set_deed(SavedDeed {
                given: Some(given.into()),
                is_given_earlier: false,
                ..deed
            });
        }
    }

    /// A look has found this name. If it is the one from before, that is still all
    /// that is known.
    fn name_deed(&mut self, id: &DeedId, given: &str) {
        if let Some(deed) = self.known.deeds.get_mut(id)
            && deed.given.as_deref() != Some(given)
        {
            deed.given = Some(given.into());
            deed.is_given_earlier = false;
        }
    }

    pub fn change_deed(&mut self, id: &DeedId, state: DeedState) {
        if let Some(deed) = self.known.get(id).cloned() {
            self.set_deed(at_state(deed, state, Timestamp::now()));
        }
    }

    /// What a later look has found. Returns whether that settles the deed, or its
    /// state changed since the look began.
    fn found(&mut self, saved: &SavedDeed, end: &End) -> bool {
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
            End::Made(_) => {
                self.is_made_by_last(&saved.id);
                return true;
            }
            End::OneOf(_) => DeedState::Made,
            End::Absent(_) => DeedState::NotMade,
        };
        self.change_deed(&saved.id, state);
        true
    }

    /// Notes what a later look has found. Returns whether that settles the deed, which it
    /// can't if something has changed there since.
    pub fn note_found(&mut self, saved: &SavedDeed, deed: &Deed, end: &End) -> bool {
        let is_settled = self.found(saved, end);
        if is_settled {
            let label = label(deed);
            self.log_action(&label, &result(end, &label));
            if end.made().is_some() {
                self.was_made(&saved.id);
            }
        }
        is_settled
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
        if is_there {
            self.was_made(id);
        }
    }

    /// What follows here from a deed that GitHub surely made.
    pub fn was_made(&mut self, id: &DeedId) {
        self.turn_was_made(id);
        self.notes_were_sent(id);
    }

    pub fn is_made(&self, id: &DeedId) -> bool {
        let deed = self.known.get(id);
        deed.is_some_and(|deed| deed.state == DeedState::Made)
    }
}

/// Also those whose words are in the text.
fn notes_of(errand: &Errand) -> Vec<SentNote> {
    let Deed::Review { lines, .. } = &errand.deed else {
        return Vec::new();
    };
    let in_text = errand.text.iter().flat_map(|text| &text.notes);
    lines
        .iter()
        .chain(in_text)
        .map(LineRemark::as_sent)
        .collect()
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
