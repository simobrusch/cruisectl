//! A made-up run that waits before it goes on.

use serde_json::{Value, json};

use super::Data;

pub(crate) const RUN: &str = "/repos/shop/pay/actions/runs/9";
pub(crate) const PENDING: &str = "/repos/shop/pay/actions/runs/9/pending_deployments";
pub(crate) const APPROVALS: &str = "/repos/shop/pay/actions/runs/9/approvals";

/// The run 9, in its second attempt. Alex started it first, and then Lena.
pub(crate) fn run() -> Value {
    json!({
        "id": 9,
        "run_attempt": 2,
        "status": "waiting",
        "conclusion": null,
        "head_sha": "a1b2c3d4e5",
        "head_commit": {"id": "a1b2c3d4e5", "message": "Add card form\n\nWith a test."},
        "actor": {"id": 101, "login": "alex"},
        "triggering_actor": {"id": 102, "login": "lena"},
    })
}

pub(crate) fn user(login: &str) -> Value {
    json!({"type": "User", "reviewer": {"id": 1, "login": login, "type": "User"}})
}

pub(crate) fn team(name: &str) -> Value {
    json!({"type": "Team", "reviewer": {"id": 2, "name": name, "slug": "a-team"}})
}

/// An environment that the run waits for, and whether the user may approve it.
pub(crate) fn waiting(id: u64, name: &str, may_approve: bool, reviewers: &[Value]) -> Value {
    json!({
        "environment": {"id": id, "name": name, "node_id": "EN_1"},
        "wait_timer": 0,
        "wait_timer_started_at": null,
        "current_user_can_approve": may_approve,
        "reviewers": reviewers,
    })
}

/// What this person said about the environments with these IDs.
pub(crate) fn answer(by: u64, state: &str, comment: &str, environments: &[u64]) -> Value {
    let environment = |id: &u64| json!({"id": id, "name": format!("environment-{id}")});
    let environments: Vec<Value> = environments.iter().map(environment).collect();
    json!({
        "state": state,
        "comment": comment,
        "user": {"id": by, "login": format!("user-{by}")},
        "environments": environments,
    })
}

impl Data {
    /// The run as it is now, and what it waits for.
    pub(crate) fn waits(self, run: Value, waiting: &[Value]) -> Self {
        self.page(RUN, run).page(PENDING, json!(waiting))
    }
}
