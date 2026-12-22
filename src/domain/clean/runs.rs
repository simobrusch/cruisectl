//! What older attempts and the workflow runs tell beyond the newest checks.

use super::{Evidence, Gap};
use crate::domain::Check;
use crate::domain::checks::{Outcome, Weighed, weigh};

/// The workflow runs that count, without those that failed because of a check
/// that we name anyway. All of them are weighed first, or a run would seem to
/// count because the newer one that replaces it is left out.
pub(super) fn runs_to_explain(e: &Evidence, checks: &Weighed) -> Weighed {
    let has_failed = |check: &Check| check.state.outcome() == Outcome::Failed;
    let named = checks.all();
    let is_open = |run: &Check| {
        let is_cause = |check: &Check| check.run == run.run && has_failed(check);
        !(has_failed(run) && run.run.is_some() && named.iter().any(is_cause))
    };
    weigh(e.runs.iter().flatten().cloned().collect()).only(is_open)
}

/// The doubts about checks that a newer attempt may not really replace.
pub(in crate::domain) fn maybe_replaced(checks: &Weighed) -> Vec<Gap> {
    let maybe = |check: &Check| Gap::MaybeReplaced(check.name.clone());
    let start_again = |check: &Check| match check.run {
        Some(run) => Gap::CancelledThenSkipped {
            check: check.name.clone(),
            run,
        },
        None => maybe(check),
    };
    let skipped = checks.skipped_later.iter().map(start_again);
    checks
        .maybe_replaced
        .iter()
        .map(maybe)
        .chain(skipped)
        .collect()
}
