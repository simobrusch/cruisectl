//! One conversation, and all that can happen to it in any order. Whatever that is, the
//! next reading has to end with what a simple model says.

use std::collections::BTreeSet;
use std::time::Duration;

use super::super::fake::Reply;
use super::talk::{id, turn};
use super::*;
use crate::domain::{DeedId, RemarkId};
use crate::ports::PortError;

/// Longer than all looks for a lost answer.
const LATE: Duration = Duration::from_secs(25);

/// What is true on GitHub, and what counts of what the user said.
struct Model {
    w: World,
    request: u64,
    is_resolved: bool,
    /// The remarks of an AI are numbered from 1.
    written: usize,
    /// What the user saw when they resolved the thread. Nothing if it is open.
    settled: BTreeSet<usize>,
    /// What they rejected since they opened it the last time.
    rejected: BTreeSet<usize>,
    /// The tries whose answers got lost, and whether GitHub made them.
    lost: Vec<(DeedId, bool)>,
    /// Whether the engine doesn't know yet who is logged in.
    has_started: bool,
}

impl Model {
    async fn new() -> Self {
        let w = World::new().await;
        w.tell_talk(false, &["1"]).await;
        let model = Self {
            w,
            request: 0,
            is_resolved: false,
            written: 1,
            settled: BTreeSet::new(),
            rejected: BTreeSet::new(),
            lost: Vec::new(),
            has_started: false,
        };
        model.breaks();
        model
    }

    /// GitHub can't be read from now on.
    fn breaks(&self) {
        self.w.t.fake.on_github(Reply {
            error: Some(PortError::NoAnswer("GitHub is away.".into())),
            ..Reply::default()
        });
    }

    fn all(&self) -> BTreeSet<usize> {
        (1..=self.written).collect()
    }

    fn names(&self) -> Vec<String> {
        self.all().iter().map(ToString::to_string).collect()
    }

    /// GitHub answers the next question with what is true now, after so long.
    async fn is_told(&self, delay: Duration) {
        let names = self.names();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        self.w.tell_of_talk(self.is_resolved, &names).await;
        self.w.t.fake.on_github(Reply {
            delay,
            ..Reply::default()
        });
    }

    async fn reads(&mut self) {
        // One that is on its way comes first.
        sleep(LATE * 2).await;
        self.is_told(Duration::ZERO).await;
        self.w.t.engine.sync().await;
        self.w.t.engine.saved().await;
        self.has_started = false;
        self.breaks();
    }

    /// The user resolves the thread, or opens it again.
    async fn turns(&mut self, is_made: bool, is_lost: bool) {
        self.request += 1;
        let names = self.names();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let deed = turn(&self.w.pr().id, !self.is_resolved, &names);
        if is_lost {
            self.w.hands.answer(Err(lost()));
            let id = DeedId::of(Some(&self.w.login()), &deed);
            self.lost.retain(|(known, _)| *known != id);
            self.lost.push((id, is_made));
        }
        self.w.agree(self.request, &deed).await;
        if is_made {
            self.is_resolved = !self.is_resolved;
            self.settled = BTreeSet::new();
            if self.is_resolved {
                self.settled = self.all();
            } else {
                self.rejected = BTreeSet::new();
            }
        }
    }

    async fn does(mut self, event: char) -> Self {
        // Until then, nobody knows who is logged in, and nothing can be sent.
        if self.has_started && "tdnj".contains(event) {
            self.reads().await;
        }
        match event {
            'a' => self.written += 1,
            'r' => self.reads().await,
            // It is read now, but that takes a while.
            's' => {
                sleep(LATE * 2).await;
                self.is_told(LATE).await;
                let engine = self.w.t.engine.clone();
                tokio::spawn(async move { engine.sync().await });
                wait_ms(1).await;
                self.breaks();
            }
            't' => self.turns(true, false).await,
            'd' => self.turns(true, true).await,
            'n' => self.turns(false, true).await,
            'j' => {
                for remark in &self.all() - &self.settled {
                    self.w.reject(&remark.to_string()).await;
                    self.rejected.insert(remark);
                }
            }
            'h' => {
                for doubt in self.w.t.now().doubts.clone() {
                    let mut lost = self.lost.iter();
                    let known = lost.find(|(id, _)| *id == doubt.id);
                    let is_made = known.expect("it got lost").1;
                    self.w.t.engine.settle(&doubt.id, doubt.at, is_made).await;
                }
            }
            'c' => {
                // A reading that is on its way would still save what it brings.
                self.w.t.engine.give_up_running();
                self.w.t.engine.saved().await;
                self.w = self.w.after_a_crash().await;
                self.has_started = true;
            }
            other => panic!("{other}"),
        }
        self
    }

    fn open(&self) -> Vec<RemarkId> {
        let open = &(&self.all() - &self.settled) - &self.rejected;
        open.iter().map(|remark| id(&remark.to_string())).collect()
    }
}

async fn play(events: &str) {
    let mut model = Model::new().await;
    for event in events.chars() {
        model = model.does(event).await;
    }
    model.reads().await;
    assert_eq!(model.w.open(), model.open(), "{events}");
    model = model.does('c').await;
    model.reads().await;
    assert_eq!(model.w.open(), model.open(), "{events} and a restart");
}

/// `t`: the user turns the conversation, which is resolved then, or open again. `d`: the
/// same, but the answer gets lost. `n`: that got lost before GitHub had it. `a`: an AI
/// writes. `j`: the user rejects what is open. `r`: a reading. `s`: one that arrives late.
/// `h`: the user says what they saw on GitHub. `c`: the engine ends, and another one starts.
const ORDERS: &[&str] = &[
    // After a lost answer, an AI writes before the next reading.
    "da", "dca", "dha", "dsa", "sda", "dra", "nra", "jtrda",
    // A lost try and a later one.
    "nat", "nad", "nact", "natr", "nsat", "dadt", "datt", "ddat", "tnad", "tnhat",
    // A reason from after the click.
    "jtdj", "jtdhj", "jtdjc", "tdaj", "jtdjtr", "tndj",
    // Opened and resolved again, with a reading from in between.
    "trtsta", "trdsda", "trtsca", "drtsna",
];

#[tokio::test(start_paused = true)]
async fn whatever_happens_only_what_the_user_settled_is_settled() {
    for events in ORDERS {
        play(events).await;
    }
}
