//! What a work does when the engine starts again.

use super::turn::Turn;
use super::{Next, StepRecord, Work};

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
