//! The moves that all events have in common.

use jiff::Timestamp;

use super::finishing::needs_a_word;
use super::readiness::without_check;
use super::{
    Before, Conversation, Counts, Hold, LoopRules, Need, Next, Order, Phase, REVIEWS, ROUNDS,
    RoundMark, Step, StepRecord, TRIES, Tree, Why, Work,
};

/// One call of [`super::next`]: the rules and the time.
#[derive(Clone, Copy)]
pub(super) struct Turn<'a> {
    pub rules: &'a LoopRules,
    pub now: Timestamp,
}

impl Turn<'_> {
    /// Goes on with this step. If the user holds the work, it only remembers
    /// that this is the next one.
    pub fn go_to(self, work: Work, step: Step) -> Next {
        let work = Work {
            wait: None,
            ..self.enter(work, Phase::Doing(step))
        };
        if let Some(next) = first_ends(&work) {
            return next;
        }
        match step {
            _ if work.hold.is_some() => Next::rest(work),
            Step::Folder => self.begin(work, step),
            _ if work.files.is_unread() => self.begin(work, Step::ReadFolder),
            Step::AskCopilot if !self.rules.copilot => self.go_to(work, Step::Review),
            Step::Push if needs_a_word(&work) => self.ask_to_finish(work),
            Step::Push if self.rules.ask_before_push => self.hold(work, Hold::AskPush),
            _ => self.go_at_once(work, step),
        }
    }

    /// The same without a question before a push.
    pub fn go_at_once(self, work: Work, step: Step) -> Next {
        if let Some(need) = self.refusal(&work, step) {
            self.ask(work, need)
        } else if step.needs_agent() {
            Next::rest(self.wait(work, Why::Slot))
        } else if step.looks_first() {
            let (work, record) = self.record(work, step, 0);
            let order = Some(Order::LookUp(record));
            Next { work, order }
        } else {
            self.begin(work, step)
        }
    }

    /// Why the step may not begin before the user has a say.
    pub fn refusal(self, work: &Work, step: Step) -> Option<Need> {
        let is_review = matches!(step, Step::AskCopilot | Step::Review);
        if is_review && work.counts.reviews >= REVIEWS {
            return Some(Need::ReviewsUsed);
        }
        let limit = work.limit_reached(self.rules);
        limit.filter(|_| step.needs_agent()).map(Need::WorkLimit)
    }

    /// The next step of an agent that had to wait. It asks nothing, as `Start`
    /// does that if it has to.
    pub fn wait_for_slot(self, work: Work) -> Next {
        if work.files.is_unread() {
            self.begin(work, Step::ReadFolder)
        } else {
            Next::rest(self.wait(work, Why::Slot))
        }
    }

    /// Orders the step now. For an agent, the work needs a slot first.
    pub fn begin(self, work: Work, step: Step) -> Next {
        if step == Step::Push && needs_a_word(&work) {
            // It was only looked at so far, or the last try has ended.
            return self.ask_to_finish(Work { step: None, ..work });
        }
        let attempt = work.counts.failed.saturating_add(1);
        let (work, record) = self.record(work, step, attempt);
        let order = Some(Order::Do(record));
        Next { work, order }
    }

    fn record(self, work: Work, step: Step, attempt: u8) -> (Work, StepRecord) {
        let id = work.next_id(self.now);
        let is_writer = step.needs_agent() && !step.is_apart();
        // An ID that a program has seen can't begin another conversation, so a
        // start that failed gets a new one.
        let new = Conversation {
            id,
            is_started: false,
        };
        let known = work.conversation.filter(|known| known.is_started);
        let conversation = match step {
            _ if step.is_apart() => Some(new),
            _ if is_writer => known.or(Some(new)),
            _ => None,
        };
        let before = Before {
            head: match step {
                // A merge may be only here, but others see the pushed commit.
                Step::Review | Step::AskCopilot => work.pushed.clone(),
                _ => work.head.clone(),
            },
            tree: work.tree().cloned(),
            conversation,
            told: if is_writer {
                work.open.clone()
            } else {
                Vec::new()
            },
        };
        let record = StepRecord {
            id,
            step,
            attempt,
            before,
            began: self.now,
            is_left: false,
            is_stopped: false,
            is_counted: false,
            is_gone: false,
            why: None,
        };
        let files = if step.changes_files() {
            work.files.clone().begun(&record)
        } else {
            work.files.clone()
        };
        let phase = match step {
            Step::ReadFolder => work.phase,
            _ => Phase::Doing(step),
        };
        let work = Work {
            step: Some(record.clone()),
            conversation: conversation.filter(|_| is_writer).or(work.conversation),
            wait: None,
            counts: Counts {
                steps: work.counts.steps.wrapping_add(1),
                ..work.counts
            },
            files,
            ..self.enter(work, phase)
        };
        (work, record)
    }

    /// Another try of a step that failed or didn't happen, or the question if
    /// there were enough. One that we stopped has not failed.
    pub fn retry(self, work: Work, record: &StepRecord, need: Need) -> Next {
        let step = record.step;
        let work = tried(work, record);
        if work.counts.failed >= TRIES {
            self.ask(work, without_check(step, need))
        } else if step.looks_first() && work.hold.is_none() {
            // The user has allowed it already.
            self.begin(work, step)
        } else {
            self.proceed(work)
        }
    }

    pub fn look(work: Work, record: StepRecord) -> Next {
        let order = Some(Order::LookUp(record));
        Next { work, order }
    }

    pub fn ask(self, work: Work, need: Need) -> Next {
        self.hold(work, Hold::Needs(need))
    }

    /// Holds the work. A question is stronger than a pause, but while the user
    /// has the folder, nothing is asked: all of it is looked at again later.
    pub fn hold(self, work: Work, hold: Hold) -> Next {
        if work.hold == Some(Hold::TakenOver) {
            return Next::rest(work);
        }
        Next::rest(Work {
            hold: Some(hold),
            wait: None,
            since: self.now,
            ..work
        })
    }

    /// Goes on in the phase that it is in. While a step is open, it has to end
    /// first.
    pub fn proceed(self, work: Work) -> Next {
        match work.phase {
            _ if work.hold.is_some() => Next::rest(work),
            Phase::Doing(step) => self.go_to(work, step),
            Phase::Checking => self.check(work),
            _ if work.phase.is_over() => Next::rest(work),
            _ => first_ends(&work).unwrap_or_else(|| Next::rest(work)),
        }
    }

    /// Waits for what GitHub says about the commit that was pushed. If our
    /// reviewer hasn't read it yet, that comes first.
    pub fn check(self, work: Work) -> Next {
        let work = Work {
            wait: None,
            ..self.enter(work, Phase::Checking)
        };
        if let Some(next) = first_ends(&work) {
            next
        } else if work.pushed.is_some() && work.reviewed != work.pushed {
            self.go_to(work, Step::AskCopilot)
        } else {
            Next::rest(self.wait(work, Why::ChecksStarting))
        }
    }

    /// Starts a round with the open points, or asks if all are used up.
    pub fn start_round(self, work: Work) -> Next {
        let work = remember_round(work, Vec::new());
        if work.round >= ROUNDS {
            let open = work.open.clone();
            let work = self.enter(work, Phase::Checking);
            return self.ask(work, Need::RoundsUsed(open));
        }
        let with_fix = |mark: RoundMark| RoundMark {
            has_fix: true,
            ..mark
        };
        let counts = Counts {
            is_merged: false,
            ..work.counts
        };
        let work = Work {
            round: work.round + 1,
            past: work.past.into_iter().map(with_fix).collect(),
            counts,
            ..work
        };
        self.go_to(work, Step::Fix)
    }

    /// The step in which an agent can change something.
    pub fn repair(self, work: Work) -> Next {
        let step = match work.phase {
            _ if work.pushed.is_some() => Step::Fix,
            Phase::Doing(step @ (Step::Folder | Step::Readiness | Step::Plan)) => step,
            _ => Step::Build,
        };
        self.go_to(work, step)
    }

    /// The team gets the work. What GitHub shows is a question from now on.
    pub fn give_to_team(self, work: Work) -> Next {
        let open = Vec::new();
        self.finish(Work { open, ..work }, Phase::WithTeam)
    }

    /// Leaves the way for one of the last phases, whatever it does.
    pub fn finish(self, work: Work, phase: Phase) -> Next {
        let order = work.step.is_some().then_some(Order::Stop);
        let step = work.step.clone().map(|record| StepRecord {
            is_left: true,
            is_stopped: true,
            ..record
        });
        let work = Work {
            step,
            hold: None,
            wait: None,
            is_finishing: false,
            ..self.enter(work, phase)
        };
        Next { work, order }
    }

    pub fn enter(self, work: Work, phase: Phase) -> Work {
        let since = if work.phase == phase {
            work.since
        } else {
            self.now
        };
        Work {
            phase,
            since,
            ..work
        }
    }
}

/// The look at the step that is still open. Nothing else may begin before that is
/// over, or two programs could work in one folder.
fn first_ends(work: &Work) -> Option<Next> {
    let record = StepRecord {
        is_left: true,
        ..work.step.clone()?
    };
    let work = Work {
        step: Some(record.clone()),
        ..work.clone()
    };
    Some(if work.hold.is_some() {
        Next::rest(work)
    } else {
        Turn::look(work, record)
    })
}

/// The work after another try of its step has come to nothing.
pub(super) fn tried(work: Work, record: &StepRecord) -> Work {
    let more = u8::from(!record.is_stopped);
    let counts = Counts {
        failed: work.counts.failed.saturating_add(more),
        ..work.counts
    };
    Work {
        step: None,
        wait: None,
        counts,
        ..work
    }
}

/// Keeps what a round starts with, once for the same files.
pub(super) fn remember_round(work: Work, failures: Vec<super::Fingerprint>) -> Work {
    let is_known = |tree: &Tree| work.past.last().is_some_and(|last| last.tree == *tree);
    let tree = work.tree().cloned().filter(|tree| !is_known(tree));
    let mark = tree.map(|tree| RoundMark {
        tree,
        failures,
        has_fix: false,
    });
    let past = work.past.into_iter().chain(mark).collect();
    Work { past, ..work }
}
