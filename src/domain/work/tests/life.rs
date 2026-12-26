//! One life of a work: what happens to it at random, and what it orders.

use fastrand::Rng;
use jiff::{SignedDuration, Timestamp};
use uuid::Uuid;

use super::github::random_facts;
use super::ledger::Ledger;
use super::promises::{Tally, assert_promises};
use super::support::*;
use super::world::World;
use crate::domain::work::*;

pub struct Life {
    pub random: Rng,
    pub world: World,
    pub rules: LoopRules,
    pub work: Work,
    pub order: Option<Order>,
    pub now: Timestamp,
    tally: Tally,
    pub ledger: Ledger,
    /// How often the user allowed more time and money.
    pub more: u64,
    /// Orders given so far, so that each has its own words.
    pub orders: usize,
}

impl Life {
    pub fn new(random: Rng) -> Self {
        let mut random = random;
        let rules = LoopRules {
            ask_before_push: random.u8(..4) == 0,
            copilot: random.bool(),
            ..if random.u8(..3) == 0 {
                tight()
            } else {
                LoopRules::default()
            }
        };
        // Few lives get far by themselves, so half of them start later.
        let work = if random.bool() {
            queued()
        } else {
            // Some have few rounds left, or none.
            let round = random.u8(..=ROUNDS);
            Work {
                round,
                ..checking(queued())
            }
        };
        Self {
            random,
            world: World::of(&work),
            rules,
            work,
            order: None,
            now: now(),
            tally: Tally::default(),
            ledger: Ledger::default(),
            more: 0,
            orders: 0,
        }
    }

    fn tell(&mut self, event: &Event) {
        let next = next(&self.work, event, &self.rules, self.now);
        assert_promises(&self.work, event, &next);
        self.ledger
            .follow(&self.work, event, &next.work, &self.world);
        self.assert_limits(&next);
        if let Event::User(wish) = event {
            self.remember(wish, &next.work);
        }
        self.tally.count(&self.work, event, &next);
        self.work = next.work;
        self.order = next.order;
    }

    /// No agent begins after the time or the money is used up.
    fn assert_limits(&self, next: &Next) {
        if let Some(Order::Do(record)) = &next.order
            && record.step.needs_agent()
        {
            let spent = next.work.spent;
            let price = spent.micro_dollars.unwrap_or(0);
            assert!(spent.seconds < self.rules.seconds * (self.more + 1));
            assert!(price < self.rules.micro_dollars * (self.more + 1));
        }
    }

    /// What the user allowed changes what the world accepts.
    fn remember(&mut self, wish: &Wish, after: &Work) {
        let is_about_files = matches!(
            &self.work.hold,
            Some(Hold::Needs(Need::NoProgress { sign, .. }))
                if matches!(sign, Standstill::OldTree | Standstill::MaybeOldTree | Standstill::Undone)
        );
        if is_about_files && matches!(wish, Wish::Go | Wish::SendBack(_)) {
            self.world.has_answer = true;
        } else if *wish == Wish::TakeOver && self.work.tree().is_none() {
            self.world.has_answer = false;
        }
        match (wish, &self.work.hold) {
            (Wish::Accept(ids), Some(Hold::Weakened(_))) => {
                self.world.weak.retain(|id| !ids.contains(id));
            }
            (Wish::Go, Some(Hold::Needs(Need::RerunsUsed { run }))) => {
                assert!(after.reruns.iter().all(|reruns| reruns.run != *run));
                self.world.reruns.remove(run);
            }
            (Wish::SendBack(_), _) if *after != self.work => self.new_rounds(true),
            // A fix that was cut short goes on in the same round.
            (Wish::Go, Some(Hold::Needs(Need::NoProgress { sign, .. })))
                if *sign != Standstill::SameFailure
                    && self.work.phase != Phase::Doing(Step::Test) => {}
            (Wish::Go, Some(Hold::Needs(Need::RoundsUsed(_) | Need::NoProgress { .. }))) => {
                self.new_rounds(true);
            }
            (Wish::Decide { .. }, Some(Hold::Needs(Need::Disputed(_)))) if after.hold.is_none() => {
                self.new_rounds(true);
            }
            (Wish::Go, Some(Hold::Needs(Need::WorkLimit(_)))) => self.more += 1,
            (Wish::Go, Some(Hold::Needs(Need::NotFinished { left, .. })))
                if !left.orders.is_empty() && !matches!(self.work.phase, Phase::Doing(_)) =>
            {
                self.new_rounds(true);
            }
            // What the user did or wanted there needs no round.
            (Wish::HandBack(_), Some(Hold::TakenOver))
            | (Wish::Undo, Some(Hold::Weakened(_)))
            | (Wish::Go, Some(Hold::Needs(Need::TestsRed | Need::NotFinished { .. }))) => {
                self.world.is_new_round = false;
            }
            _ => {}
        }
    }

    fn new_rounds(&mut self, is_new_round: bool) {
        self.world.rounds = 0;
        self.world.is_new_round = is_new_round;
    }

    /// The engine dies and the next one reads what was saved.
    fn crash(&mut self) {
        let text = serde_json::to_string(&self.work).expect("write");
        let restarted = after_restart(&Work::read(&self.work.place(), &text));
        assert_eq!(restarted.work.hold, self.work.hold);
        assert_eq!(restarted.work.phase, self.work.phase);
        assert!(!matches!(restarted.order, Some(Order::Do(_))));
        assert!(restarted.order.is_none() || self.work.hold.is_none());
        self.work = restarted.work;
        self.order = restarted.order;
    }

    /// Carries out the order, or a part of it, and dies before saving the end.
    pub fn carry_out_and_crash(&mut self) {
        match self.order.take() {
            Some(Order::Do(record)) => {
                if self.random.u8(..4) > 0 {
                    let work = self.work.clone();
                    self.world.carry_out(&work, &record, &mut self.random);
                }
            }
            Some(Order::LookUp(_) | Order::Stop | Order::ReadFacts) => {}
            None => return,
        }
        self.crash();
        self.answer_look_up();
    }

    fn answer_look_up(&mut self) {
        if let Some(Order::LookUp(record)) = self.order.take() {
            let found = match self.random.u8(..20) {
                0 => Found::Unclear,
                1 => Found::ForeignCommit,
                2 => Found::Failed {
                    why: "no login".into(),
                    again: self.random.bool(),
                },
                _ => self.world.look_up(&self.work, &record),
            };
            let step = record.id;
            let spent = self.random.bool().then(Spent::default);
            self.tell(&Event::Found { step, found, spent });
        }
    }

    /// Carries out the order without a crash.
    pub fn carry_out(&mut self) {
        match self.order.clone() {
            Some(Order::Do(record)) => {
                let work = self.work.clone();
                self.world.carry_out(&work, &record, &mut self.random);
                let event = Event::Ended {
                    step: record.id,
                    end: self.world.end(&record, &mut self.random),
                    spent: Spent {
                        seconds: self.random.u64(..600),
                        micro_dollars: self.random.bool().then(|| self.random.u64(..600_000)),
                        ..Spent::default()
                    },
                };
                self.tell(&event);
            }
            Some(Order::LookUp(_)) => self.answer_look_up(),
            Some(Order::Stop) => {
                self.order = None;
                if self.work.step.is_some() {
                    self.tell(&ends(&self.work, StepEnd::Stopped));
                }
            }
            None if self.work.hold.is_some() && self.random.bool() => {
                self.tell(&Event::User(Wish::Go));
            }
            Some(Order::ReadFacts) => {
                let facts = random_facts(self.random.fork(), &self.world, &self.work);
                self.tell(&Event::Facts(Box::new(facts)));
            }
            None if self.random.bool() => self.tell(&Event::Time),
            None => self.tell(&Event::Start),
        }
    }

    /// Something that has nothing to do with the order.
    pub fn disturb(&mut self) {
        let kept = self.order.clone();
        let event = match self.random.u8(..10) {
            0..=3 if self.work.pushed.is_some() => Event::Facts(Box::new(random_facts(
                self.random.fork(),
                &self.world,
                &self.work,
            ))),
            nth if nth >= 4 && !self.work.begun.is_empty() || matches!(nth, 4..=6) => {
                let mut wish = self.random_wish();
                let has_folder = self.work.hold == Some(Hold::TakenOver);
                if has_folder && matches!(wish, Wish::HandBack(_) | Wish::Drop) {
                    let before = self.world.folder.clone();
                    self.world.work_by_hand(&mut self.random);
                    // Who only looked may not notice what an agent took away.
                    if self.world.folder != before {
                        self.ledger.worked_by_hand(&self.work, &self.world);
                    }
                }
                if let Wish::HandBack(tree) = &mut wish {
                    tree.clone_from(&self.world.folder);
                }
                Event::User(wish)
            }
            7 => {
                self.now = self.random_time();
                Event::Time
            }
            8 => self.odd_end(),
            _ if self.random.bool() => self.stale_event(),
            _ => Event::Start,
        };
        let running = self.run_meanwhile();
        let open = |work: &Work| work.step.as_ref().map(|record| record.id);
        let before = open(&self.work);
        self.tell(&event);
        if let Some(record) = running {
            self.end_late(&record);
            return;
        }
        // The step still runs if nothing has ended it.
        if self.order.is_none() && open(&self.work) == before && self.work.hold.is_none() {
            self.order = kept;
        }
    }

    /// Sometimes the step has begun when something else happens.
    fn run_meanwhile(&mut self) -> Option<StepRecord> {
        match self.order.clone() {
            Some(Order::Do(record)) if self.random.bool() => {
                let work = self.work.clone();
                self.world.carry_out(&work, &record, &mut self.random);
                Some(record)
            }
            _ => None,
        }
    }

    /// The end of a step comes after another event, maybe too late.
    fn end_late(&mut self, record: &StepRecord) {
        let order = self.order.clone();
        let is_open = |work: &Work| work.step.as_ref().is_some_and(|open| open.id == record.id);
        let was_open = is_open(&self.work);
        let event = Event::Ended {
            step: record.id,
            end: self.world.end(record, &mut self.random),
            spent: Spent::default(),
        };
        self.tell(&event);
        if !was_open {
            assert_eq!(self.order, None, "an old step has a say");
            self.order = order;
        }
    }

    /// An end that can come for any open step, before the step did anything.
    fn odd_end(&mut self) -> Event {
        let until = (self.random.bool()).then(|| self.random_time());
        let ends_of_step = [
            StepEnd::Limit(LimitKind::Time),
            StepEnd::UsageLimit { until },
            StepEnd::Login("login".into()),
            StepEnd::GaveUp("push it to main".into()),
            StepEnd::Stalled,
            StepEnd::Done(Yield::Nothing),
        ];
        let is_agent = |record: &StepRecord| record.step.needs_agent();
        match &self.work.step {
            Some(record) if is_agent(record) => {
                let end = ends_of_step[self.random.usize(..ends_of_step.len())].clone();
                ends(&self.work, end)
            }
            _ => Event::Time,
        }
    }

    fn stale_event(&mut self) -> Event {
        let step = Uuid::from_u128(self.random.u128(..));
        if self.random.bool() {
            let found = Found::Done(Yield::Reviewed);
            let spent = None;
            Event::Found { step, found, spent }
        } else {
            let (end, spent) = (StepEnd::Done(Yield::Reviewed), Spent::default());
            Event::Ended { step, end, spent }
        }
    }

    fn random_time(&mut self) -> Timestamp {
        let hours = match self.random.u8(..10) {
            0 => return Timestamp::MIN,
            1 => return Timestamp::MAX,
            2 => -1000,
            3 => 1000,
            _ => 1,
        };
        let later = self.now.checked_add(SignedDuration::from_hours(hours));
        later.unwrap_or(now())
    }

    /// From here on the user answers all questions and nothing goes wrong.
    pub fn finish(&mut self) {
        self.world.is_calm = true;
        self.crash();
        for _ in 0..300 {
            if self.work.phase.is_over() {
                return;
            }
            match self.order.clone() {
                Some(Order::Do(_) | Order::Stop) => self.carry_out(),
                Some(Order::LookUp(record)) => {
                    let step = record.id;
                    let found = self.world.look_up(&self.work, &record);
                    let spent = Some(Spent::default());
                    self.tell(&Event::Found { step, found, spent });
                }
                Some(Order::ReadFacts) | None => {
                    let event = self.helpful_event();
                    self.tell(&event);
                }
            }
        }
        panic!("it never ends: {:?}", self.work);
    }

    fn helpful_event(&mut self) -> Event {
        let work = &self.work;
        match (&work.hold, work.phase) {
            (Some(Hold::TakenOver), _) => Event::User(Wish::HandBack(self.world.folder.clone())),
            (Some(Hold::Weakened(ids)), _) => {
                self.world.weak.clear();
                Event::User(Wish::Accept(ids.clone()))
            }
            (Some(Hold::Needs(Need::Disputed(open))), _) => Event::User(Wish::Decide {
                point: open[0].clone(),
                is_wanted: self.random.bool(),
            }),
            (Some(_), _) => Event::User(Wish::Go),
            (None, Phase::Clean) => Event::User(Wish::Sent),
            // It waits for a look at the step.
            (None, _) if work.step.is_some() => Event::Time,
            (None, Phase::Checking) => Event::Facts(Box::new(facts(work))),
            (None, Phase::WithTeam) => {
                let pr = PrState::Merged;
                Event::Facts(Box::new(Facts { pr, ..facts(work) }))
            }
            _ => match work.wait {
                Some(Waiting { until: Some(t), .. }) => {
                    self.now = t;
                    Event::Time
                }
                _ => Event::Start,
            },
        }
    }
}

/// Little time and money for the whole work.
fn tight() -> LoopRules {
    LoopRules {
        seconds: 40 * 60,
        micro_dollars: 1_500_000,
        ..LoopRules::default()
    }
}
