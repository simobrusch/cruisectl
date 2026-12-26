//! What the user wants from a work.

use jiff::SignedDuration;

use super::files::see_theirs;
use super::finishing::needs_a_word;
use super::turn::Turn;
use super::{
    Counts, Hold, Need, Next, Open, Order, OrderId, Phase, Rejection, Standstill, Step, StepRecord,
    Tree, WeakId, Why, Wish, Work,
};
use crate::clean::clean;

impl Turn<'_> {
    pub(super) fn user(self, work: Work, wish: &Wish) -> Next {
        match wish {
            // Without knowing where it belongs, nothing may begin.
            _ if !work.has_place() && !matches!(wish, Wish::Pause | Wish::Drop) => Next::rest(work),
            Wish::Pause => self.pause(work),
            Wish::Go => self.go_on(work),
            Wish::GoAs { seen, .. } if work.may_change_login(*seen) => self.go_on(work),
            Wish::GoAs { .. } => Next::rest(work),
            Wish::TakeOver => self.take_over(work),
            Wish::HandBack(tree) => self.take_back(work, tree),
            Wish::Accept(ids) => self.accept(work, ids),
            Wish::Undo => self.undo(work),
            Wish::Decide { point, is_wanted } => self.decide(work, point, *is_wanted),
            Wish::SendBack(text) => self.send_back(work, text),
            Wish::Sent if work.pr.is_none() || work.hold == Some(Hold::TakenOver) => {
                Next::rest(work)
            }
            Wish::Sent => self.sent(work),
            Wish::Drop => self.finish(work, Phase::Dropped),
        }
    }

    fn pause(self, work: Work) -> Next {
        if work.hold.is_some() {
            return Next::rest(work);
        }
        self.stop(work, Hold::Paused)
    }

    fn take_over(self, work: Work) -> Next {
        if work.base.is_none() || work.hold == Some(Hold::TakenOver) {
            return Next::rest(work);
        }
        let files = work.files.clone().taken();
        self.stop(Work { files, ..work }, Hold::TakenOver)
    }

    fn stop(self, work: Work, hold: Hold) -> Next {
        let order = work.step.is_some().then_some(Order::Stop);
        let step = work.step.clone().map(|record| StepRecord {
            is_stopped: true,
            ..record
        });
        let next = self.hold(Work { step, ..work }, hold);
        Next { order, ..next }
    }

    /// Everything is looked at again, whatever was there before: the user may
    /// have changed anything. A step that hasn't ended yet comes first.
    fn take_back(self, work: Work, tree: &Tree) -> Next {
        if work.hold != Some(Hold::TakenOver) {
            return Next::rest(work);
        }
        let (work, doubt) = see_theirs(start_afresh(work), tree);
        let counts = Counts {
            is_merged: false,
            ..work.counts
        };
        // Of an order, nobody knows whether the user has carried it out.
        let is_order = |open: &&Open| open.order().is_some();
        let work = Work {
            open: work.open.iter().filter(is_order).cloned().collect(),
            // What an agent had begun may be gone now.
            begun: Vec::new(),
            past: Vec::new(),
            is_finishing: false,
            counts,
            ..work
        };
        let work = match doubt {
            // The user may not know that a step has taken their change away.
            Some(sign) => {
                let open = Vec::new();
                self.ask(work, Need::NoProgress { sign, open }).work
            }
            None => work,
        };
        self.go_to(work, Step::Test)
    }

    fn accept(self, work: Work, ids: &[WeakId]) -> Next {
        let Some(Hold::Weakened(weak)) = &work.hold else {
            return Next::rest(work);
        };
        let left: Vec<WeakId> = weak
            .iter()
            .filter(|id| !ids.contains(id))
            .cloned()
            .collect();
        if left.is_empty() {
            self.resume(Work { hold: None, ..work })
        } else {
            let hold = Some(Hold::Weakened(left));
            Next::rest(Work { hold, ..work })
        }
    }

    /// Only what the user wants fixed stops being rejected. For the rest, the reason of the
    /// agent still has to reach its comment on GitHub.
    fn decide(self, work: Work, point: &Open, is_wanted: bool) -> Next {
        let is_kept = |old: &Rejection| !is_wanted || old.point != *point;
        let rejected = work.rejected.iter().filter(|old| is_kept(old));
        let work = Work {
            rejected: rejected.cloned().collect(),
            ..work
        };
        match (&work.hold, work.phase) {
            (Some(Hold::Needs(Need::Disputed(open))), _) => {
                let left = open.iter().filter(|other| *other != point);
                let left: Vec<Open> = left.cloned().collect();
                if left.is_empty() {
                    self.look_anew(new_rounds(start_afresh(work)))
                } else {
                    let hold = Some(Hold::Needs(Need::Disputed(left)));
                    Next::rest(Work { hold, ..work })
                }
            }
            (Some(_), _) if !is_wanted && work.asks_for_words() => {
                let left = work.open.iter().filter(|other| *other != point);
                let open: Vec<Open> = left.cloned().collect();
                let is_settled = open.is_empty();
                let work = Work { open, ..work };
                if is_settled {
                    self.look_anew(new_rounds(start_afresh(work)))
                } else {
                    Next::rest(work)
                }
            }
            (None, Phase::Checking | Phase::Clean) => {
                let described = None;
                self.look_anew(Work { described, ..work })
            }
            _ => Next::rest(work),
        }
    }

    /// An answer from a window that still shows the time before doesn't count any more, also
    /// if the clock of the computer went back meanwhile.
    fn look_anew(self, work: Work) -> Next {
        let later = work.since.saturating_add(SignedDuration::from_millis(1));
        let since = later.map_or(self.now, |later| later.max(self.now));
        let next = self.check(work);
        Next {
            work: Work { since, ..next.work },
            ..next
        }
    }

    fn undo(self, work: Work) -> Next {
        let Some(Hold::Weakened(weak)) = &work.hold else {
            return Next::rest(work);
        };
        let work = weak.iter().cloned().fold(work.clone(), |work, check| {
            with_order(work, |id| Open::Undo { id, check })
        });
        self.repair(start_afresh(work))
    }

    fn send_back(self, work: Work, text: &str) -> Next {
        let rests = matches!(work.phase, Phase::Checking | Phase::Clean | Phase::WithTeam);
        let may = work.hold.is_some() || rests;
        let is_theirs = work.hold == Some(Hold::TakenOver) || work.base.is_none();
        if !may || is_theirs || clean(text).trim().is_empty() {
            return Next::rest(work);
        }
        // Whoever sends it back from there knows that people read it.
        let is_finishing = work.is_finishing
            || work.phase == Phase::WithTeam
            || matches!(&work.hold, Some(Hold::Needs(Need::NotFinished { .. })));
        let text = text.to_owned();
        let work = with_order(work, |id| Open::Wish { id, text });
        let work = Work {
            is_finishing,
            round: 0,
            past: Vec::new(),
            ..start_afresh(work)
        };
        match work.step.clone() {
            // First it has to be clear what this step did.
            Some(record) if !record.is_left && work.phase == Phase::Doing(record.step) => {
                // The fix that goes on is the first of the new rounds.
                let round = u8::from(record.step == Step::Fix);
                Self::look(Work { round, ..work }, record)
            }
            _ if work.pushed.is_some() => self.carry_out_orders(work),
            _ => self.repair(work),
        }
    }

    /// A round for what the user wants. A conflict that GitHub sees has to be in the folder
    /// first, or no agent can solve it.
    pub(super) fn carry_out_orders(self, work: Work) -> Next {
        let is_unmerged = |open: &Open| matches!(open, Open::Conflict(files) if files.is_empty());
        if !work.open.iter().any(is_unmerged) {
            return self.start_round(work);
        }
        let counts = Counts {
            merges: work.counts.merges.saturating_add(1),
            ..work.counts
        };
        self.go_to(Work { counts, ..work }, Step::MergeMain)
    }

    fn go_on(self, work: Work) -> Next {
        let Some(hold) = work.hold.clone() else {
            return Next::rest(work);
        };
        match hold {
            // These need more than a yes.
            Hold::TakenOver | Hold::Weakened(_) | Hold::Needs(Need::Disputed(_)) => {
                Next::rest(work)
            }
            Hold::AskPush if needs_a_word(&work) => self.ask_to_finish(work),
            Hold::AskPush => self.go_at_once(start_afresh(work), Step::Push),
            Hold::Paused => self.resume(Work { hold: None, ..work }),
            // The commit is the same, so only another review can tell whether the words are
            // right now.
            Hold::Needs(_) if work.asks_for_words() => self.check(Work {
                reviewed: None,
                ..new_rounds(start_afresh(work))
            }),
            Hold::Needs(need) => self.answer(start_afresh(work), &need),
        }
    }

    /// "Go on" allows once more what the question was about.
    fn answer(self, work: Work, need: &Need) -> Next {
        match need {
            Need::WorkLimit(_) => {
                let counts = Counts {
                    more: work.counts.more.saturating_add(1),
                    ..work.counts
                };
                self.resume(Work { counts, ..work })
            }
            Need::RerunsUsed { run } => {
                let others = work.reruns.iter().filter(|reruns| reruns.run != *run);
                let reruns = others.copied().collect();
                self.resume(Work { reruns, ..work })
            }
            // The user may have allowed or installed what they lack. An agent would get the
            // old result, for money.
            Need::TestsRed => self.go_to(work, Step::Test),
            Need::GaveUp(_) if work.counts.is_red => self.go_to(work, Step::Test),
            Need::NotFinished { .. } => self.finish_the_rest(work),
            // The points may be old by now, so GitHub is read again first.
            Need::RoundsUsed(_) => self.check(new_rounds(work)),
            Need::NoProgress {
                sign: Standstill::SameFailure,
                ..
            } => self.start_round(new_rounds(work)),
            // What the question named is settled. If GitHub still sees a point,
            // it comes back with the next facts.
            Need::NoProgress { open: named, .. } => {
                let is_left = |open: &&Open| !named.contains(open);
                let open = work.open.iter().filter(is_left).cloned().collect();
                let work = Work { open, ..work };
                // A fix that was cut short is still the same one.
                self.resume(match work.phase {
                    Phase::Doing(Step::Test) => new_rounds(work),
                    _ => work,
                })
            }
            // The review got lost, so there has to be another one.
            Need::WaitedTooLong(Why::OwnReview) => self.check(Work {
                reviewed: None,
                ..work
            }),
            _ => self.resume(work),
        }
    }

    /// Goes on where it was. Of a step that has begun, nobody knows how far it
    /// came.
    pub(super) fn resume(self, work: Work) -> Next {
        match (work.phase, work.step.clone()) {
            (Phase::Doing(step), Some(record)) if record.step == step && !record.is_left => {
                Self::look(Work { wait: None, ..work }, record)
            }
            _ => self.proceed(work),
        }
    }
}

impl Work {
    /// Whether it asks the user to correct the title or the description. Any other question
    /// about a fix comes while the work is still in that step.
    fn asks_for_words(&self) -> bool {
        let is_about_fix = |need: &Need| {
            matches!(
                need,
                Need::StepFailed {
                    step: Step::Fix,
                    ..
                }
            )
        };
        matches!(&self.hold, Some(Hold::Needs(need)) if is_about_fix(need))
            && self.phase == Phase::Checking
    }
}

/// The work with one order more, which gets the next number.
fn with_order(work: Work, order: impl FnOnce(OrderId) -> Open) -> Work {
    let OrderId(number) = work.next_order;
    let order = order(work.next_order);
    Work {
        open: work.open.into_iter().chain([order]).collect(),
        next_order: OrderId(number.saturating_add(1)),
        ..work
    }
}

/// Whether the question is about older files that are in the folder now.
fn is_about_files(hold: &Hold) -> bool {
    use Standstill::{MaybeOldTree, OldTree, Undone};
    matches!(
        hold,
        Hold::Needs(Need::NoProgress {
            sign: OldTree | MaybeOldTree | Undone,
            ..
        })
    )
}

/// Free of its hold and of the tries before it. Whoever goes on after a question
/// has read it.
fn start_afresh(work: Work) -> Work {
    let files = if work.hold.as_ref().is_some_and(is_about_files) {
        work.files.answered()
    } else {
        work.files
    };
    let counts = Counts {
        failed: 0,
        red: 0,
        merges: 0,
        reviews: 0,
        ..work.counts
    };
    Work {
        hold: None,
        wait: None,
        waited: Vec::new(),
        described: None,
        files,
        counts,
        ..work
    }
}

/// As many rounds as at the start. The last one stays known, so that a fix that
/// changes nothing is still noticed.
pub(super) fn new_rounds(work: Work) -> Work {
    let last = work.past.last().cloned();
    Work {
        round: 0,
        past: last.into_iter().collect(),
        ..work
    }
}
