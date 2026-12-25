//! What a run waits for.

use crate::domain::{Deployment, Deployments, Run, RunState};

const PRODUCTION: u64 = 7;

pub(super) fn of(run: &Run) -> Deployments {
    let production = Deployment {
        environment: PRODUCTION,
        name: "production".into(),
        may_approve: Some(true),
        reviewers: vec!["alex".into(), "jonas".into()],
        wait_minutes: 0,
    };
    let is_waiting = run.state == RunState::WaitingForApproval;
    Deployments {
        attempt: run.attempt,
        head: run.head.clone(),
        title: "Release 2.14.0".into(),
        started_by: Some("lena".into()),
        is_mine: false,
        waiting: is_waiting.then_some(production).into_iter().collect(),
    }
}
