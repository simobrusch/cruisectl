//! A board that several people change, as random as it gets.

use std::sync::LazyLock;

use fastrand::Rng;

use super::*;
use crate::domain::{IssueId, Spot, samples};
use crate::jira::rank::is_there;

pub(super) type List = Option<u64>;
pub(super) const LISTS: [List; 3] = [None, Some(1), Some(2)];
pub(super) const STORIES: usize = 8;
/// No list lags for longer than this.
pub(super) const LONGEST: Duration = Duration::from_secs(100);

/// All stories in rank order, each with its list.
pub(super) type Order = Vec<(StoryKey, List)>;

/// Somebody's change. It made the order with the same number.
pub(super) struct Event {
    pub(super) is_ours: bool,
    pub(super) keys: Vec<StoryKey>,
    pub(super) at: Duration,
}

/// A list as Jira sent it, and which order each story is from.
pub(super) struct Raw {
    pub(super) stories: Vec<Story>,
    pub(super) from: Vec<(StoryKey, usize)>,
}

pub(super) struct World {
    pub(super) random: Rng,
    pub(super) now: Duration,
    pub(super) orders: Vec<Order>,
    /// One for each order; the first one is the start.
    pub(super) events: Vec<Event>,
    /// The latest order that a list has shown.
    pub(super) shown: usize,
    has_colleague: bool,
    /// The board of the user.
    board: Vec<(List, Vec<StoryKey>)>,
    /// From which order the lists had each story since the start.
    pub(super) seen: Vec<(StoryKey, usize)>,
    /// The same, but only what a sync brought to the board.
    pub(super) known: Vec<(StoryKey, usize)>,
    own: Own,
    /// Plans without an answer that Jira never made.
    pub(super) unmade: Vec<Reordered>,
    /// Our changes as we knew them, each with the number of its order.
    pub(super) made: Vec<(usize, Reordered)>,
}

pub(super) fn moment(at: Duration) -> Moment {
    let clock: crate::clock::Clock = Box::new(move || at);
    Moment::now(&clock)
}

pub(super) fn story(key: &StoryKey, sprint: List, rank: u32) -> Story {
    // Thousands of runs need it, and to make all of them takes longer than the
    // code that is tested.
    static ANY: LazyLock<Story> = LazyLock::new(|| samples::stories().remove(0));
    Story {
        id: IssueId(key.0.clone()),
        key: key.clone(),
        sprint,
        rank,
        ..ANY.clone()
    }
}

pub(super) fn in_list(order: &Order, list: List) -> Vec<StoryKey> {
    let here = order.iter().filter(|(_, other)| *other == list);
    here.map(|(key, _)| key.clone()).collect()
}

pub(super) fn spot(order: &[StoryKey], list: List, key: &StoryKey) -> Option<Spot> {
    let at = order.iter().position(|other| other == key)?;
    Some(Spot {
        sprint: list,
        previous: at.checked_sub(1).map(|at| order[at].clone()),
        next: order.get(at + 1).cloned(),
    })
}

/// Puts stories before or behind another one.
pub(super) fn put(order: &mut Order, keys: &[StoryKey], list: List, place: Option<&Place>) {
    let Some(place) = place else {
        for (key, other) in order.iter_mut() {
            if keys.contains(key) {
                *other = list;
            }
        }
        return;
    };
    let (Place::Before(other) | Place::After(other)) = place;
    order.retain(|(key, _)| !keys.contains(key));
    let at = order.iter().position(|(key, _)| key == other);
    let at = at.expect("a neighbor") + usize::from(matches!(place, Place::After(_)));
    order.splice(at..at, keys.iter().map(|key| (key.clone(), list)));
}

/// What becomes of a plan.
#[derive(Clone, Copy, PartialEq)]
enum Fate {
    Made,
    Refused,
    /// Without an answer, and Jira didn't make it.
    Lost,
}

impl World {
    pub(super) fn new(seed: u64, has_colleague: bool) -> Self {
        let mut random = Rng::with_seed(seed);
        let mut order: Order = Vec::new();
        for number in 0..STORIES {
            let list = LISTS[random.usize(..LISTS.len())];
            order.push((StoryKey(number.to_string()), list));
        }
        let start = Event {
            is_ours: false,
            keys: Vec::new(),
            at: Duration::ZERO,
        };
        Self {
            random,
            now: Duration::ZERO,
            board: LISTS.map(|list| (list, in_list(&order, list))).to_vec(),
            orders: vec![order],
            events: vec![start],
            shown: 0,
            has_colleague,
            seen: Vec::new(),
            known: Vec::new(),
            own: Own::default(),
            unmade: Vec::new(),
            made: Vec::new(),
        }
    }

    pub(super) fn truth(&self) -> &Order {
        self.orders.last().expect("an order")
    }

    pub(super) fn time_goes_on(&mut self) {
        self.now += Duration::from_secs(self.random.u64(..15));
        self.shown = self.random.usize(self.shown..self.orders.len());
    }

    /// Mostly what was shown last, or newer, and sometimes older.
    pub(super) fn some_order(&mut self) -> usize {
        let is_old = |event: &Event| self.now.saturating_sub(event.at) > LONGEST;
        let oldest = self.events.iter().rposition(is_old).unwrap_or(0);
        let falls_back = self.has_colleague && self.random.usize(..4) == 0;
        let first = if falls_back { 0 } else { self.shown };
        self.random.usize(first.max(oldest)..self.orders.len())
    }

    /// Reads a list in one or two pages.
    pub(super) fn read(&mut self, list: List) -> Raw {
        let (one, two) = (self.some_order(), self.some_order());
        let has_pages = self.has_colleague && self.random.usize(..3) == 0;
        let (first, second) = if has_pages { (one, two) } else { (one, one) };
        if !self.has_colleague {
            // These lists only lag, they never fall back.
            self.shown = self.shown.max(first);
        }
        let start = in_list(&self.orders[first], list);
        let rest = in_list(&self.orders[second], list);
        let cut = self.random.usize(..=start.len());
        let mut from: Vec<(StoryKey, usize)> = Vec::new();
        let start = start.into_iter().take(cut).map(|key| (key, first));
        let rest = rest.into_iter().skip(cut).map(|key| (key, second));
        for (key, order) in start.chain(rest) {
            if from.iter().all(|(other, _)| *other != key) {
                from.push((key, order));
            }
        }
        self.seen.extend(from.iter().cloned());
        let stories = (0..)
            .zip(&from)
            .map(|(rank, (key, _))| story(key, list, rank));
        Raw {
            stories: stories.collect(),
            from,
        }
    }

    pub(super) fn sync(&mut self) {
        for list in LISTS {
            let raw = self.read(list);
            self.known.extend(raw.from.iter().cloned());
            let shown = self.own.arrange_read(raw.stories, &[], moment(self.now));
            self.set_board(list, &ranked(&shown, list));
        }
    }

    pub(super) fn set_board(&mut self, list: List, order: &[StoryKey]) {
        for (other, stories) in &mut self.board {
            if *other == list {
                *stories = order.to_vec();
            } else {
                stories.retain(|key| !order.contains(key));
            }
        }
    }

    pub(super) fn shown(&self, list: List) -> Vec<StoryKey> {
        let found = self.board.iter().find(|(other, _)| *other == list);
        found.expect("a list").1.clone()
    }

    pub(super) fn event(&mut self, order: Order, keys: Vec<StoryKey>, is_ours: bool) {
        self.orders.push(order);
        self.events.push(Event {
            is_ours,
            keys,
            at: self.now,
        });
    }

    /// Someone ranks, plans, removes or adds a story.
    pub(super) fn colleague(&mut self) {
        let mut order = self.truth().clone();
        let (key, list) = order[self.random.usize(..order.len())].clone();
        match self.random.usize(..6) {
            0 if order.len() > 4 => order.retain(|(other, _)| *other != key),
            1 => {
                let new = StoryKey(format!("new{}", self.orders.len()));
                let at = self.random.usize(..=order.len());
                order.insert(at, (new.clone(), list));
                return self.event(order, vec![new], false);
            }
            kind => {
                let is_new_list = kind < 4;
                let to = LISTS[self.random.usize(..LISTS.len())];
                let to = if is_new_list { to } else { list };
                let others = in_list(&order, to);
                let others: Vec<&StoryKey> = others.iter().filter(|x| **x != key).collect();
                let place = (!others.is_empty()).then(|| {
                    let other = others[self.random.usize(..others.len())].clone();
                    let is_after = self.random.bool();
                    let place = if is_after {
                        Place::After
                    } else {
                        Place::Before
                    };
                    place(other)
                });
                put(&mut order, std::slice::from_ref(&key), to, place.as_ref());
            }
        }
        if order != *self.truth() {
            self.event(order, vec![key], false);
        }
    }

    /// The user ranks a story of the board. Says so if that overwrote a change
    /// of the colleague without a word.
    pub(super) fn rank(&mut self) -> Result<(), String> {
        let list = LISTS[self.random.usize(..LISTS.len())];
        let board = self.shown(list);
        if board.len() < 2 {
            return Ok(());
        }
        let key = board[self.random.usize(..board.len())].clone();
        let expected = spot(&board, list, &key).expect("a spot");
        let raw = self.read(list);
        let is_fine = self
            .own
            .explain(&key, &expected, &raw.stories, moment(self.now));
        let picture = self.own.arrange(raw.stories.clone(), moment(self.now));
        let before = ranked(&picture, list);
        if is_fine != Explained::Yes {
            return Ok(());
        }
        let others: Vec<&StoryKey> = before.iter().filter(|other| **other != key).collect();
        let Some(other) = self.random.choice(&others) else {
            return Ok(());
        };
        let place = if self.random.usize(..4) == 0 {
            Place::After((*others.last().expect("another story")).clone())
        } else {
            Place::Before((*other).clone())
        };
        // Then nothing is sent.
        let is_there_in =
            |order: &[StoryKey]| is_there(&spot(order, list, &key).expect("a spot"), &place);
        if is_there_in(&before) && is_there_in(&ranked(&raw.stories, list)) {
            return Ok(());
        }
        let overwritten = self.overwritten(&key, list, &expected, &raw);
        self.change(&[key], list, Some(place), before);
        overwritten
    }

    /// The user plans some stories of one list.
    pub(super) fn plan(&mut self) {
        let from = LISTS[self.random.usize(..LISTS.len())];
        let to = LISTS[self.random.usize(..LISTS.len())];
        let mut keys = self.shown(from);
        self.random.shuffle(&mut keys);
        let raw = self.read(from);
        let picture = self.own.arrange(raw.stories.clone(), moment(self.now));
        keys.truncate(self.random.usize(1..=3));
        keys.retain(|key| raw.from.iter().any(|(other, _)| other == key));
        if from == to || keys.is_empty() {
            return;
        }
        let target = self.read(to);
        // Two lists have it, so nothing is sent.
        keys.retain(|key| target.stories.iter().all(|story| story.key != *key));
        if keys.is_empty() {
            return;
        }
        let before = ranked(&self.own.arrange(target.stories, moment(self.now)), to);
        let last = before.iter().rfind(|key| !keys.contains(key));
        let place = last.map(|last| Place::After(last.clone()));
        if place.is_none() {
            keys.truncate(1);
        }
        let is_there = |key: &StoryKey| self.truth().iter().any(|(other, _)| other == key);
        let are_there = keys.iter().all(is_there);
        // Jira also refuses a plan behind a story that is gone.
        let has_place = last.is_none_or(is_there);
        let fate = match self.random.usize(..8) {
            _ if !are_there => Fate::Refused,
            0 if self.has_colleague => Fate::Refused,
            1 if self.has_colleague => Fate::Lost,
            _ => Fate::Made,
        };
        if fate == Fate::Refused || (fate == Fate::Made && !has_place) {
            return;
        }
        for key in &keys {
            self.own.note_left(key, &raw.stories, moment(self.now));
            self.own.note_left(key, &picture, moment(self.now));
        }
        if fate == Fate::Made {
            return self.change(&keys, to, place, before);
        }
        let plan = Reordered {
            sprint: to,
            keys,
            place,
            before,
        };
        self.own
            .note_order(&plan.keys, plan.clone(), moment(self.now));
        self.unmade.push(plan);
    }

    /// Jira makes our change, unless a story of it is gone.
    pub(super) fn change(
        &mut self,
        keys: &[StoryKey],
        to: List,
        place: Option<Place>,
        before: Vec<StoryKey>,
    ) {
        let mut order = self.truth().clone();
        let is_there = |key: &StoryKey| order.iter().any(|(other, _)| other == key);
        let neighbor = place.as_ref().map(|place| match place {
            Place::Before(key) | Place::After(key) => key,
        });
        if !keys.iter().chain(neighbor).all(is_there) {
            return;
        }
        put(&mut order, keys, to, place.as_ref());
        let change = Reordered {
            sprint: to,
            keys: keys.to_vec(),
            place,
            before,
        };
        self.event(order, keys.to_vec(), true);
        self.made.push((self.orders.len() - 1, change.clone()));
        self.own.note_order(keys, change.clone(), moment(self.now));
        self.set_board(to, &change.after());
    }
}
