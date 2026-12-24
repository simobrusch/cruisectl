//! Many random interleavings of our changes, those of others, and syncs,
//! with refusals, lost answers, failed fetches and a slow disk.

mod alone;
mod claim;
mod crash;
mod ends;
mod expected;
mod places;
mod told;
mod tries;
mod watcher;

use jiff::{SignedDuration, Timestamp};

use self::told::Endings;
use self::watcher::Watcher;
use super::fake::Reply;
use super::*;
use crate::domain::Story;
use crate::engine::board::Step;
use crate::jira::refused;
use crate::ports::{LoginProblem, Place, PortError};

const SEED: u64 = 0x1a2b_3c4d_5e6f_7081;
/// Takes a few seconds. For a long run, set `RANDOM_ROUNDS`, for example to 300.
const ROUNDS: u64 = 30;
/// A round that ends with a stop is shorter.
const STOPS_PER_ROUND: u64 = 4;
const TICKS: u64 = 60;
/// The stories that Jira refuses at a time.
const LOCKED: [&[&str]; 4] = [&[], &[], &["PAY-151", "PAY-160"], &["PAY-142", "PAY-157"]];
/// The lists that Jira does not hand out at a time.
const MISSING: [&[Option<u64>]; 6] = [&[], &[], &[], &[Some(43)], &[None], &[Some(42), Some(43)]];
const COLUMNS: [&str; 4] = ["To Do", "In Progress", "In Review", "Done"];

fn rounds() -> u64 {
    match std::env::var("RANDOM_ROUNDS") {
        Ok(number) => number.parse().expect("RANDOM_ROUNDS is a number"),
        Err(_) => ROUNDS,
    }
}

/// Without errors, but slow enough to see a change that waited.
fn quick() -> Reply {
    Reply {
        wait: Duration::from_millis(2),
        delay: Duration::from_millis(2),
        ..Reply::default()
    }
}

/// Xorshift: the same numbers on every run.
struct Random(u64);

impl Random {
    fn below(&mut self, end: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % end
    }

    fn index_below(&mut self, end: usize) -> usize {
        usize::try_from(self.below(end as u64)).expect("below a usize")
    }

    fn pick<T: Clone>(&mut self, items: &[T]) -> T {
        items[self.index_below(items.len())].clone()
    }

    /// Never at once, so that a new change can be looked at.
    fn reply(&mut self) -> Reply {
        Reply {
            wait: Duration::from_millis(2 + self.below(400)),
            delay: Duration::from_millis(2 + self.below(400)),
            takes: self.index_below(3),
            lands_in: self.pick(&[None, Some("Released")]),
            refuses: self.pick(&LOCKED),
            ..Reply::default()
        }
    }

    fn change_reply(&mut self) -> Reply {
        let reply = self.reply();
        let late = Duration::from_secs(30);
        let failing = |error| Reply {
            error: Some(error),
            ..reply.clone()
        };
        match self.below(24) {
            0 => failing(PortError::Refused("No.".into())),
            1 => failing(PortError::Other("Lost.".into())),
            2 => failing(PortError::NoAnswer("Broken off.".into())),
            3 => failing(PortError::Offline),
            // Jira makes the change, but its answer is lost.
            4 => Reply {
                delay: late,
                ..reply
            },
            5 => Reply {
                wait: late,
                ..reply
            },
            _ => reply,
        }
    }

    fn fetch_reply(&mut self) -> Reply {
        let reply = self.reply();
        let error = match self.below(16) {
            0 => Some(PortError::Other("Lost.".into())),
            1 => Some(PortError::Offline),
            2 => Some(PortError::NoAnswer("Broken off.".into())),
            3 => Some(refused(LoginProblem::Rejected)),
            4 => {
                let milliseconds = i64::try_from(self.below(8_000)).expect("small");
                let until = Timestamp::now() + SignedDuration::from_millis(milliseconds);
                Some(PortError::Busy { until })
            }
            _ => None,
        };
        let delay = if self.below(24) == 0 {
            Duration::from_secs(30)
        } else {
            reply.delay
        };
        Reply {
            delay,
            error,
            missing: self.pick(&MISSING),
            has_copies: self.below(2) == 0,
            ..reply
        }
    }

    /// What a colleague does to the same story, so that the waiting change does
    /// not start from where it was asked.
    fn against(&mut self, waiting: Action) -> Action {
        match waiting {
            Action::MoveStory { key, .. } => move_to(&key.0, self.pick(&COLUMNS)),
            Action::Rank { key, .. } => set_sprint(&[&key.0], self.pick(&LISTS)),
            Action::SetSprint { keys, .. } => {
                let key = self.pick(&keys);
                set_sprint(&[&key.0], self.pick(&LISTS))
            }
            Action::Undo { .. } | Action::SkipUndo => waiting,
        }
    }

    /// Often for a story of which the last change is not done.
    fn action(&mut self, stories: &[Story], pending: &[StoryKey]) -> Action {
        let mut story = self.pick(stories);
        if !pending.is_empty() && self.below(2) == 0 {
            let key = self.pick(pending);
            let known = stories.iter().find(|story| story.key == key);
            story = known.expect("known story").clone();
        }
        match self.below(7) {
            0 => move_to(&story.key.0, self.pick(&COLUMNS)),
            1 => set_sprint(&[&story.key.0], self.pick(&LISTS)),
            2 | 3 => {
                let mut names = vec![story.key.0];
                for _ in 0..=self.below(2) {
                    let other = self.pick(stories).key.0;
                    if !names.contains(&other) {
                        names.push(other);
                    }
                }
                let names: Vec<&str> = names.iter().map(String::as_str).collect();
                set_sprint(&names, self.pick(&LISTS))
            }
            _ => {
                let mut list = ranked(stories.to_vec(), story.sprint);
                list.retain(|name| *name != story.key.0);
                let at = self.index_below(list.len() + 1);
                rank(&story.key.0, list.get(at).map(String::as_str))
            }
        }
    }
}

fn first_waiting(t: &Setup) -> Option<Action> {
    let state = t.engine.lock();
    let mut waiting = state.wishes.iter().map(|wish| wish.action.clone());
    waiting.find(|action| *action != Action::undo())
}

/// One engine with random changes, a colleague, and syncs.
struct Game {
    t: Setup,
    random: Random,
    watcher: Watcher,
    syncs: Vec<JoinHandle<()>>,
    has_slow_disk: bool,
}

impl Game {
    async fn new(round: u64) -> Self {
        // Half of the rounds as users have it, for both kinds of stops.
        let t = if round % 4 < 2 {
            polite_engine().await
        } else {
            synced_engine().await
        };
        Self {
            t,
            random: Random(SEED ^ (round + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15)),
            watcher: Watcher::default(),
            syncs: Vec::new(),
            has_slow_disk: round.is_multiple_of(3),
        }
    }

    async fn tick(&mut self, when: &str) {
        let Self {
            t,
            random,
            watcher,
            syncs,
            has_slow_disk,
        } = self;
        t.fake.on_fetch(random.fetch_reply());
        t.fake.on_change(random.change_reply());
        if *has_slow_disk {
            let lag = random.below(400);
            t.engine.lock().store.be_slow(Duration::from_millis(lag));
        }
        match random.below(12) {
            0..=3 => {
                let action = random.action(&t.now().stories, &t.now().pending);
                watcher.start(t, action).await;
            }
            4 | 5 | 9 => watcher.start(t, Action::undo()).await,
            what @ (6 | 10 | 11) => {
                let jira = t.fake.stories().await;
                let aimed = first_waiting(t).map(|waiting| random.against(waiting));
                let is_aimed = aimed.is_some();
                let anything = (what == 6).then(|| random.action(&jira, &[]));
                if let Some(action) = aimed.or(anything) {
                    watcher.change_elsewhere(t, action, &jira).await;
                }
                if is_aimed {
                    // In time, so that the change that waits starts from it.
                    t.fake.on_fetch(quick());
                    syncs.push(t.start_sync_by_hand().await);
                    watcher.look(t).await;
                }
            }
            7 | 8 => {
                if random.below(2) == 0 {
                    // Right after a change, its old copies are really old.
                    t.fake.on_fetch(Reply {
                        missing: random.pick(&MISSING[3..]),
                        has_copies: true,
                        ..quick()
                    });
                }
                syncs.push(t.start_sync_by_hand().await);
                watcher.look(t).await;
            }
            _ => {}
        }
        // Now and then long enough for a lost answer.
        let pause = if random.below(20) == 0 {
            21_000
        } else {
            random.below(150)
        };
        watcher.pass(t, pause).await;
        settle().await;
        watcher.check(t, when).await;
    }
}

impl Game {
    /// Starts an undo of several steps. A colleague takes the neighbor of one
    /// of them away, and the engine has to look at Jira.
    async fn trouble_an_undo(&mut self) {
        let (t, random, watcher) = (&self.t, &mut self.random, &mut self.watcher);
        t.fake.on_change(quick());
        t.fake.on_fetch(Reply::default());
        watcher.pass(t, 60_000).await;
        t.sync_by_hand().await;
        let names = t.ranked(Some(42));
        let count = names.len().min(2 + random.index_below(5));
        let names: Vec<&str> = names[..count].iter().map(String::as_str).collect();
        t.fake.on_change(random.reply());
        watcher.start(t, set_sprint(&names, Some(43))).await;
        watcher.pass(t, 1_000).await;

        watcher.start(t, Action::undo()).await;
        watcher.pass(t, random.below(1_500)).await;
        if let Some(neighbor) = a_neighbor(t) {
            t.elsewhere(set_sprint(&[&neighbor], None)).await;
        }
        t.sync_by_hand().await;
        t.fake.on_fetch(random.reply());
        watcher.pass(t, random.below(1_500)).await;
        settle().await;
        watcher.drop_finished();
    }
}

/// The story that the next waiting rank goes before.
fn a_neighbor(t: &Setup) -> Option<String> {
    let state = t.engine.lock();
    let mut steps = state.changes.iter().flat_map(|change| &change.steps);
    steps.find_map(|step| match step {
        Step::Rank { before, .. } => before.as_ref().map(StoryKey::to_string),
        _ => None,
    })
}

/// Lets everyone go first who woke up at the same moment.
async fn settle() {
    for _ in 0..20 {
        tokio::task::yield_now().await;
    }
}

async fn play(round: u64) -> Watcher {
    let mut game = Game::new(round).await;
    for tick in 0..TICKS {
        game.tick(&format!("round {round}, tick {tick}")).await;
    }
    let Game {
        t,
        mut watcher,
        syncs,
        ..
    } = game;
    t.fake.on_fetch(Reply::default());
    t.fake.on_change(quick());
    // First, because it looks while time passes.
    watcher.pass(&t, 300_000).await;
    for sync in syncs {
        sync.await.expect("sync");
    }
    watcher.check(&t, &format!("round {round}, end")).await;
    watcher.assert_all_answered();
    t.sync_by_hand().await;
    assert_like_jira(&t, &format!("round {round}")).await;
    watcher
        .assert_one_line_each(&t, &format!("round {round}"))
        .await;
    watcher
}

/// Stops the engine after a random number of ticks.
async fn play_and_stop(round: u64, endings: &mut Endings) {
    let mut game = Game::new(round).await;
    let ticks = 5 + game.random.below(20);
    for tick in 0..ticks {
        game.tick(&format!("round {round}, tick {tick}")).await;
    }
    // The other rounds also stop during changes and refusals of any kind.
    if round.is_multiple_of(2) {
        game.trouble_an_undo().await;
    }
    let Game { t, mut watcher, .. } = game;
    watcher.look(&t).await;
    let sent = t.fake.got_count();
    let got = watcher.got(&t);
    let logged = t.now().log.len();

    t.engine.give_up_running();

    let when = format!("round {round}, stop");
    assert!(t.pending().is_empty(), "{when}");
    assert_eq!(t.now().log.len(), logged, "{when}");
    wait_ms(60_000).await;
    assert_eq!(t.fake.got_count(), sent, "{when}");
    watcher.assert_one_line_each(&t, &when).await;
    for running in watcher.running {
        endings.check(running, &got, &when).await;
    }
}

async fn assert_like_jira(t: &Setup, when: &str) {
    t.assert_order_as_in_jira(when).await;
    for story in t.fake.stories().await {
        assert_eq!(t.status(&story.key.0), story.status.name, "{when}");
    }
}

#[tokio::test(start_paused = true)]
async fn random_changes_end_as_in_jira_and_are_never_shown_undone() {
    let (mut checked, mut undone, mut partly, mut refused) = (0, 0, 0, 0);
    let (mut waited, mut waited_undos) = (0, 0);
    let rounds = rounds();
    for round in 0..rounds {
        let watcher = play(round).await;
        checked += watcher.checked;
        undone += watcher.undone;
        partly += watcher.partly;
        refused += watcher.refused;
        waited += watcher.waited;
        waited_undos += watcher.waited_undos;
    }
    let rounds = usize::try_from(rounds).expect("not that many rounds");
    assert!(checked > 25 * rounds, "only {checked} checks");
    assert!(undone > rounds / 2, "only {undone} undone");
    assert!(partly > 0, "no undo was refused halfway");
    assert!(refused > rounds / 10, "only {refused} refused in part");
    assert!(waited > 2 * rounds, "only {waited} waited");
    assert!(
        waited_undos > rounds / 2,
        "only {waited_undos} undos waited"
    );
}

#[tokio::test(start_paused = true)]
async fn a_stop_tells_what_jira_got_and_answered() {
    let mut endings = Endings::default();
    for round in 0..rounds() * STOPS_PER_ROUND {
        play_and_stop(round, &mut endings).await;
    }
    let Endings {
        done,
        refused,
        unclear,
        not_sent,
        partly,
        waiting,
    } = endings;
    // A stop right after the last answer is rare, and `stop` tests it as well.
    assert!(done > 0 || rounds() < 100, "{endings:?}");
    let seen = [refused, unclear, not_sent, partly, waiting];
    assert!(seen.iter().all(|count| *count > 0), "{endings:?}");
}
