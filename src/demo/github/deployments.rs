//! What a run waits for.

use crate::domain::{Deployment, Deployments, Run, RunState};

const PRODUCTION: u64 = 7;

pub(super) fn of(run: &Run) -> Deployments {
    let production = Deployment {
        environment: PRODUCTION,
        name: "production".into(),
        may_approve: Some(true),
        reviewers: vec!["Alex".into(), "Lena".into()],
        wait_minutes: 0,
    };
    let is_waiting = run.state == RunState::WaitingForApproval;
    Deployments {
        waiting: is_waiting.then_some(production).into_iter().collect(),
    }
}
