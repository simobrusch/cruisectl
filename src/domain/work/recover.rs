//! What a work does when the engine starts again.

use jiff::Timestamp;

use super::turn::Turn;
use super::{Hold, LoopRules, Next, Phase, Step, StepRecord, Work};

/// Looks up what became of the step that was open. It repeats nothing by
/// itself, and a work that the user holds stays as it is.
pub fn after_restart(work: &Work) -> Next {
    let work = work.clone();
    if work.phase.is_over() {
        // The program of the step ended with the engine.
        return Next::rest(Work { step: None, ..work });
    }
    match work.step.clone() {
        Some(record) if work.hold.is_none() => Turn::look(work, record),
        // Nobody looks before the user goes on, and its program ended with the
        // engine.
        Some(record) => {
            let is_gone = true;
            let step = Some(StepRecord { is_gone, ..record });
            Next::rest(Work { step, ..work })
        }
        _ => Next::rest(work),
    }
}

/// Looks again for the weakened checks that the work asks about before its push, if
/// nobody knows any more what they are. `None` if it doesn't ask about any.
pub fn inspect_anew(work: &Work, rules: &LoopRules, now: Timestamp) -> Option<Next> {
    let is_asking = matches!(work.hold, Some(Hold::Weakened(_)))
        && work.phase == Phase::Doing(Step::Push)
        && work.step.is_none();
    let work = Work {
        hold: None,
        ..work.clone()
    };
    is_asking.then(|| Turn { rules, now }.go_to(work, Step::Inspect))
}
