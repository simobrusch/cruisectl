//! Starts changes, and checks after each tick that none is lost.

mod lines;
mod refused;

use std::collections::HashMap;

use self::refused::Undone;
use super::super::fake::name_of;
use super::super::*;
use super::claim::{Claim, Touches, is_in, sprint_of};
use super::ends::Ends;
use super::expected::{self, Change};
use super::places::Places;
use super::told::Facts;

pub struct Running {
    pub task: JoinHandle<ActionOutcome>,
    /// Every call that the change needs, and how many Jira got before it. No
    /// call if the engine refused it, or as long as it waits.
    pub plan: Vec<String>,
    pub calls_before: usize,
    action: Action,
    /// Its number while it waits for another change of the same story.
    waits: Option<u64>,
    /// Whether the story had no other one in its list, so that a rank needs no
    /// call.
    is_alone: bool,
    /// Its stories while it waits.
    keys: Vec<StoryKey>,
    /// What Jira must have once this is done, and the board from then on.
    claims: Vec<(Claim, Vec<u32>)>,
    undone: Option<Undone>,
}

/// `check_calls` makes sure that none of these is made up.
fn planned(t: &Setup, id: u64) -> Vec<String> {
    let state = t.engine.lock();
    let change = state.changes.iter().find(|change| change.id == id);
    let steps = &change.expect("accepted change").steps;
    steps.iter().map(expected::call).collect()
}

/// A sync may have moved the story since the change began, up to a millisecond
/// ago. `Places` checks the old status.
fn from_where_it_started(t: &Setup, id: u64, board: &mut [Story]) {
    if let Step::Move { key, from, .. } = first_step(t, id) {
        let story = board.iter_mut().find(|story| story.key == key);
        story.expect("known story").status = from;
    }
}

fn are_alone(names: &[String], board: &[Story]) -> bool {
    let is_alone = |name: &String| {
        let list = sprint_of(board, name);
        board.iter().filter(|story| story.sprint == list).count() == 1
    };
    !names.is_empty() && names.iter().all(is_alone)
}

fn first_step(t: &Setup, id: u64) -> Step {
    let state = t.engine.lock();
    let change = state.changes.iter().find(|change| change.id == id);
    let step = change.and_then(|change| change.steps.front());
    step.expect("a change with a step").clone()
}

/// A waiting rank needs its neighbor where it is.
fn assert_no_neighbor_taken(t: &Setup, id: u64) {
    let state = t.engine.lock();
    let (new, others): (Vec<_>, Vec<_>) = state.changes.iter().partition(|c| c.id == id);
    for step in others.iter().flat_map(|change| &change.steps) {
        if let Step::Rank {
            before: Some(before),
            ..
        } = step
        {
            let is_taken = new.iter().any(|change| change.keys.contains(before));
            assert!(!is_taken, "{before} is the neighbor of a waiting rank");
        }
    }
}

/// Jira may make two changes of a story in any order, if it has both.
fn assert_one_change_per_story(t: &Setup) {
    let state = t.engine.lock();
    let mut keys: Vec<_> = state.changes.iter().flat_map(|c| &c.keys).collect();
    let count = keys.len();
    keys.sort();
    keys.dedup();
    assert_eq!(keys.len(), count, "two changes of one story");
}

#[derive(Default)]
pub struct Watcher {
    touches: Touches,
    /// The last read of Jira before someone else changed the story.
    elsewhere: HashMap<String, usize>,
    pub running: Vec<Running>,
    shown: Vec<(Claim, Vec<u32>)>,
    /// Accepted changes by the number that the engine gave them.
    changes: HashMap<u64, Change>,
    /// How often each call may be sent.
    allowed: HashMap<String, usize>,
    pub checked: usize,
    pub undone: usize,
    /// Undos of which Jira refused a later step.
    pub partly: usize,
    /// Changes of which Jira refused some stories and moved the others.
    pub refused: usize,
    /// Changes that were sent after they had waited, and undos among them.
    pub waited: usize,
    pub waited_undos: usize,
    /// What Jira had got when this looked last, and the snapshot at that time.
    got: usize,
    ends: Ends,
    revision: u64,
    places: Places,
}

impl Watcher {
    pub async fn start(&mut self, t: &Setup, action: Action) {
        self.places.forget_all_but(&t.now().pending);
        self.places.note(&t.now().stories);
        let board = t.engine.lock().board.stories.clone();
        let shown = t.now().stories.clone();
        let pending = t.pending();
        let (names, calls, mut claims) = if action == Action::Undo {
            self.expect_undo(t, &board)
        } else {
            let calls = expected::calls(&action, &board);
            let claims = Claim::of(&action, &shown);
            (expected::names(&action), calls, claims)
        };
        self.keep_certain(t, &mut claims, &shown, &pending).await;

        let last = t.engine.lock().next_id();
        let task = t.start(action.clone()).await;
        let (started, waits) = self.begun_after(t, last);
        match &waits {
            // It undoes a change on its way, not the last one that is done.
            Some((_, keys)) if action == Action::Undo => {
                self.touches.add(keys.iter().map(|key| &key.0));
            }
            _ => self.touches.add(&names),
        }
        if action == Action::Undo && started.is_none() {
            // It waits, or it only dropped what waited.
            claims.clear();
        }
        let claims = self.counted(claims);
        self.running.push(Running {
            task,
            plan: Vec::new(),
            calls_before: self.got,
            action,
            waits: waits.as_ref().map(|(id, _)| *id),
            keys: waits.map(|(_, keys)| keys).unwrap_or_default(),
            is_alone: are_alone(&names, &board),
            claims,
            undone: None,
        });
        if let Some(id) = started {
            self.sent(t, self.running.len() - 1, id, calls, board);
        }
        self.look(t).await;
    }

    /// The new change that was sent, and the one that waits with its stories.
    fn begun_after(&self, t: &Setup, last: u64) -> (Option<u64>, Option<(u64, Vec<StoryKey>)>) {
        let state = t.engine.lock();
        let new = |id: &u64| *id > last;
        let mut changes = state.changes.iter().map(|change| change.id);
        let mut wishes = state.wishes.iter().map(|wish| &wish.change);
        let waits = wishes.find(|change| new(&change.id));
        let waits = waits.map(|change| (change.id, change.keys.clone()));
        let promoted = |id: &u64| self.running.iter().any(|r| r.waits == Some(*id));
        (changes.find(|id| new(id) && !promoted(id)), waits)
    }

    fn counted(&self, claims: Vec<Claim>) -> Vec<(Claim, Vec<u32>)> {
        let count = |claim: Claim| (claim.clone(), self.touches.of(&claim));
        claims.into_iter().map(count).collect()
    }

    /// The change went to Jira, which may get these calls and no others.
    fn sent(&mut self, t: &Setup, at: usize, id: u64, calls: Vec<String>, before: Vec<Story>) {
        assert_no_neighbor_taken(t, id);
        for call in calls {
            *self.allowed.entry(call).or_default() += 1;
        }
        let running = &mut self.running[at];
        running.plan = planned(t, id);
        running.waits = None;
        running.undone = Undone::by(t, id, &before);
        let action = running.action.clone();
        self.changes.insert(id, Change { action, before });
    }

    /// Lets time pass, but looks every time when something waits: no change is
    /// over within two milliseconds.
    pub async fn pass(&mut self, t: &Setup, milliseconds: u64) {
        for passed in 0..milliseconds {
            if self.running.iter().all(|running| running.waits.is_none()) {
                wait_ms(milliseconds - passed).await;
                break;
            }
            wait_ms(1).await;
            self.look(t).await;
        }
        self.look(t).await;
    }

    /// Finds out which changes do not wait any more.
    pub async fn look(&mut self, t: &Setup) {
        // Every change is published, so there is nothing new to see.
        let revision = t.now().revision;
        if self.revision == revision {
            return;
        }
        self.revision = revision;
        assert_one_change_per_story(t);
        for at in 0..self.running.len() {
            let Some(id) = self.running[at].waits else {
                continue;
            };
            let sent = {
                let state = t.engine.lock();
                if state.wishes.iter().any(|wish| wish.change.id == id) {
                    continue;
                }
                let sent = state.changes.iter().find(|change| change.id == id);
                let board = || state.board.stories.clone();
                sent.map(|change| (change.undoes, change.keys.clone(), board()))
            };
            let Some((undoes, keys, mut board)) = sent else {
                let running = &mut self.running[at];
                running.waits = None;
                let board = t.engine.lock().board.stories.clone();
                let names: Vec<String> = running.keys.iter().map(|key| key.0.clone()).collect();
                running.is_alone = are_alone(&names, &board);
                continue;
            };
            if undoes.is_none() {
                self.places.assert_shown(&first_step(t, id));
            }
            self.waited += 1;
            self.running[at].calls_before = self.got;
            let action = self.running[at].action.clone();
            let calls = match undoes {
                Some(undone) => self.expect_waited_undo(t, at, undone, &keys, &board).await,
                None => {
                    from_where_it_started(t, id, &mut board);
                    expected::calls(&action, &board)
                }
            };
            self.sent(t, at, id, calls, board);
        }
        self.places.note(&t.now().stories);
        self.got = t.fake.got_count();
    }

    /// The calls of an undo that waited. Its claims are only known now.
    async fn expect_waited_undo(
        &mut self,
        t: &Setup,
        at: usize,
        undone: u64,
        keys: &[StoryKey],
        board: &[Story],
    ) -> Vec<String> {
        self.waited_undos += 1;
        let moved: Vec<String> = keys.iter().map(|key| key.0.clone()).collect();
        let reverse = self.changes[&undone].reverse(&moved, board);
        let mut claims = reverse.claims;
        let mut pending = t.pending();
        pending.retain(|name| !moved.contains(name));
        let shown = t.now().stories.clone();
        self.keep_certain(t, &mut claims, &shown, &pending).await;
        self.running[at].claims = self.counted(claims);
        reverse.calls
    }

    /// Drops places next to a story that we cannot promise anything about.
    async fn keep_certain(
        &self,
        t: &Setup,
        claims: &mut Vec<Claim>,
        shown: &[Story],
        pending: &[String],
    ) {
        let jira = t.fake.stories().await;
        // Someone else may have changed the story, and the board lacks it: no
        // sync has read it yet, or the engine keeps its sprint for now.
        let is_known = |name: &String| {
            let read = self.elsewhere.get(name);
            read.is_none_or(|read| t.fake.last_answered() > *read)
                && is_in(shown, name, sprint_of(&jira, name))
        };
        // Two waiting changes may reach Jira in any order.
        let is_sure = |name: &String| is_known(name) && !pending.contains(name);

        claims.retain(|claim| {
            !matches!(claim, Claim::Order(..)) || claim.stories().into_iter().all(is_sure)
        });
    }

    /// The stories, calls and claims of the undo that comes next.
    fn expect_undo(&self, t: &Setup, now: &[Story]) -> (Vec<String>, Vec<String>, Vec<Claim>) {
        let state = t.engine.lock();
        let Some(undo) = state.undo.get(&t.me).and_then(|list| list.last()) else {
            return Default::default();
        };
        let moved: Vec<String> = undo.back.keys().into_iter().map(|key| key.0).collect();
        let reverse = self.changes[&undo.id].reverse(&moved, now);
        (moved, reverse.calls, reverse.claims)
    }

    pub async fn change_elsewhere(&mut self, t: &Setup, action: Action, stories: &[Story]) {
        let names = expected::names(&action);
        self.touches.add(&names);
        let read = t.fake.last_read();
        self.elsewhere
            .extend(names.into_iter().map(|name| (name, read)));
        if let Action::MoveStory { key, to, .. } = &action {
            let story = stories.iter().find(|story| story.key == *key);
            let from = &story.expect("known story").status.name;
            // Two stories may not simply go to the last column, for anyone.
            let _ = t.try_elsewhere(&key.0, from, name_of(to)).await;
        } else {
            t.elsewhere(action).await;
        }
    }

    pub async fn check(&mut self, t: &Setup, when: &str) {
        self.look(t).await;
        let jira = t.fake.stories().await;
        self.allow_other_neighbors(&t.fake.got());
        self.collect_answers(t, &jira, when).await;
        let touches = &self.touches;
        self.shown
            .retain(|(claim, count)| touches.of(claim) == *count);
        let now = t.now();
        for (claim, _) in &self.shown {
            assert!(claim.holds(&now.stories), "{when}: {claim:?} is gone");
            self.checked += 1;
        }
        self.check_calls(t, when);
        self.ends.check(t, &self.elsewhere, when);
    }

    async fn collect_answers(&mut self, t: &Setup, jira: &[Story], when: &str) {
        let got = t.fake.got();
        let (finished, running) = self
            .running
            .drain(..)
            .partition(|running: &Running| running.task.is_finished());
        self.running = running;
        for change in finished {
            let facts = Facts::new(&change.plan, &got[change.calls_before..]);
            let mut claims = change.claims;
            let outcome = change.task.await.expect("act");
            if matches!(&outcome, Failed(text) if text.contains("Sync to check.")) {
                self.ends.note_unclear(t, &change.plan);
            }
            let text = match outcome {
                // Something newer took its place, or an undo dropped it.
                Done(text) if change.plan.is_empty() => {
                    let needs_no_call = change.is_alone && text.ends_with(" to the end.");
                    let is_told = text.is_empty() || text.ends_with(" dropped.") || needs_no_call;
                    assert!(is_told, "{when}: {text} But it wasn't sent");
                    continue;
                }
                Done(text) => {
                    assert!(facts.refused.is_empty(), "{when}: {text}");
                    text
                }
                Failed(text) if !facts.refused.is_empty() => {
                    facts.check_refused(&text, when);
                    let is_made = text.contains(" Moved ") || text.contains(" Undone: ");
                    if !is_made {
                        continue;
                    }
                    self.refused += 1;
                    let is_refused = |name: &&String| facts.refused.contains(&name.as_str());
                    claims.retain(|claim| !claim.0.stories().iter().any(is_refused));
                    text
                }
                // Not if the engine refused it before the first call.
                Failed(text) if !change.plan.is_empty() => {
                    facts.check_rest(&text, when);
                    self.partly += usize::from(facts.is_refused_partly());
                    continue;
                }
                _ => continue,
            };
            self.undone += usize::from(change.action == Action::Undo);
            for claim in claims {
                if self.touches.of(&claim.0) == claim.1 {
                    let is_true = claim.0.holds(jira);
                    assert!(is_true, "{when}: {text} But not {:?}", claim.0);
                }
                self.shown.push(claim);
            }
        }
    }

    /// Every call is one that the user asked for, or the reverse of one.
    fn check_calls(&self, t: &Setup, when: &str) {
        let mut sent: HashMap<String, usize> = HashMap::new();
        for call in t.fake.changes() {
            *sent.entry(call).or_default() += 1;
        }
        for (call, count) in sent {
            let allowed = self.allowed.get(&call).copied().unwrap_or_default();
            assert!(count <= allowed, "{when}: nobody asked for {call}");
        }
    }

    pub fn drop_finished(&mut self) {
        self.running.retain(|running| !running.task.is_finished());
    }

    pub fn assert_all_answered(&self) {
        assert!(self.running.is_empty());
    }
}
