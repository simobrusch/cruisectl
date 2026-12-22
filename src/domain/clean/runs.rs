//! What the workflow runs tell beyond their checks.

use super::Evidence;
use crate::domain::Check;
use crate::domain::checks::{Outcome, Weighed};

/// The workflow runs, without those that failed because of a check that we
/// name anyway.
pub(super) fn runs_to_explain(e: &Evidence, checks: &Weighed) -> Vec<Check> {
    let has_failed = |check: &Check| check.state.outcome() == Outcome::Failed;
    let named = checks.all();
    let is_explained = |run: &Check| {
        let is_cause = |check: &Check| check.run == run.run && has_failed(check);
        has_failed(run) && run.run.is_some() && named.iter().any(is_cause)
    };
    let runs = e.runs.iter().flatten();
    runs.filter(|run| !is_explained(run)).cloned().collect()
}
