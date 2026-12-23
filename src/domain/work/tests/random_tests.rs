//! Random lives of a work, with a crash after every order.

use fastrand::Rng;
use jiff::Timestamp;

use super::ledger::Ledger;
use super::life::Life;
use super::support::now;
use crate::domain::work::*;

const SEED: u64 = 0x5eed;
const LIVES: usize = 10_000;
const EVENTS: usize = 50;

#[test]
fn no_life_breaks_a_promise_and_each_can_end() {
    let mut random = Rng::with_seed(SEED);
    let mut phases = std::collections::HashMap::<String, usize>::new();
    for nth in 0..LIVES {
        let mut life = Life::new(random.fork());
        for _ in 0..EVENTS {
            match life.random.u8(..10) {
                0..=1 => life.disturb(),
                // Half of the lives crash after every single order.
                2..=5 if nth % 2 == 1 => life.carry_out(),
                _ if life.order.is_some() => life.carry_out_and_crash(),
                _ => life.carry_out(),
            }
            let phase = format!("{:?}", life.work.phase);
            let name = phase.split(['{', ' ']).next().unwrap_or_default();
            *phases.entry(name.to_owned()).or_default() += 1;
        }
        life.finish();
    }
    // All of it has to occur, or this test shows nothing.
    for phase in [
        "Doing(Rerun",
        "Doing(Fix)",
        "Doing(MergeMain)",
        "Doing(AskCopilot)",
        "Checking",
        "Clean",
        "WithTeam",
        "Dropped",
    ] {
        let count = phases.get(phase).copied().unwrap_or(0);
        assert!(count > 100, "{phase}: {count} of {phases:?}");
    }
}

#[test]
fn no_event_in_any_state_makes_it_panic() {
    let mut random = Rng::with_seed(SEED);
    for _ in 0..LIVES {
        let mut life = Life::new(random.fork());
        for _ in 0..random.usize(..40) {
            life.disturb();
            life.carry_out();
        }
        // A part of the saved work is damaged, and all goes on.
        let mut saved = serde_json::to_value(&life.work).expect("write");
        let fields = saved.as_object_mut().expect("an object");
        let nth = random.usize(..fields.len());
        let name = fields.keys().nth(nth).expect("a field").clone();
        fields.insert(name, serde_json::json!({ "New": 1 }));
        life.work = Work::read(&life.work.place(), &saved.to_string());
        for time in [Timestamp::MIN, Timestamp::MAX, now()] {
            life.now = time;
            let _ = next(&life.work, &Event::Time, &life.rules, time);
            let _ = next(&life.work, &Event::Start, &life.rules, time);
        }
        life.world = life.world.after_damage(&life.work);
        life.ledger = Ledger::default();
        life.more = life.work.counts.more.into();
        life.finish();
    }
}
