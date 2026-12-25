//! The messages about sprints in the sample.

use super::*;

/// Fails to compile when a variant is added. Then add it to the sample too.
fn check_that_the_sample_has_all_variants() {
    let _ = |request: SprintRequest, answer: SprintAnswer, state: SprintState| {
        match request {
            SprintRequest::Create { .. }
            | SprintRequest::BeforeStart { .. }
            | SprintRequest::Start { .. }
            | SprintRequest::BeforeEnd { .. }
            | SprintRequest::Complete { .. } => {}
        }
        match answer {
            SprintAnswer::Start { .. }
            | SprintAnswer::End { .. }
            | SprintAnswer::NeedsConfirmation { .. }
            | SprintAnswer::Done(_)
            | SprintAnswer::Failed(_) => {}
        }
        match state {
            SprintState::Future | SprintState::Active | SprintState::Closed => {}
        }
    };
}

fn sprint_report() -> SprintReport {
    let item = |id: &str, sub_task_of: Option<&str>| SprintItem {
        id: IssueId(id.into()),
        key: key(),
        title: "Pay by card".into(),
        is_done: false,
        sub_task_of: sub_task_of.map(|parent| StoryKey(parent.into())),
        is_on_board: sub_task_of.is_some(),
    };
    SprintReport {
        sprint: sprint_facts(),
        done: 2,
        open: vec![item("1", None)],
        elsewhere: vec![item("2", None)],
        sub_tasks: vec![item("5", Some("1"))],
        blocking: vec![item("3", Some("4"))],
    }
}

fn sprint_requests() -> [SprintRequest; 5] {
    let goal = || "Pay in one step".to_string();
    [
        SprintRequest::Create {
            name: "Sprint 44".into(),
            goal: goal(),
        },
        SprintRequest::BeforeStart { sprint: 1 },
        SprintRequest::Start {
            seen: sprint_facts(),
            goal: goal(),
            starts: at(7),
            ends: at(8),
            agreed: Some(vec![1]),
        },
        SprintRequest::BeforeEnd { sprint: 1 },
        SprintRequest::Complete {
            seen: sprint_report(),
            to: Some(2),
            typed: "Sprint 42".into(),
        },
    ]
}

fn sprint_answers() -> Vec<SprintAnswer> {
    let states = [
        SprintState::Future,
        SprintState::Active,
        SprintState::Closed,
    ];
    let starts = states.map(|state| SprintAnswer::Start {
        sprint: SprintFacts {
            state,
            ..sprint_facts()
        },
        active: vec!["Sprint 41".into()],
    });
    let others = [
        SprintAnswer::End {
            report: sprint_report(),
            note: Some("It changed.".into()),
        },
        SprintAnswer::NeedsConfirmation {
            question: "Start it?".into(),
            active: vec![1],
        },
        SprintAnswer::Done("Started Sprint 42.".into()),
        SprintAnswer::Failed("No.".into()),
    ];
    starts.into_iter().chain(others).collect()
}

pub fn to_engine() -> Vec<ToEngine> {
    check_that_the_sample_has_all_variants();
    let message = |request| ToEngine::Sprint {
        ask: 1,
        account: Some(account()),
        request: Box::new(request),
    };
    sprint_requests().map(message).into()
}

pub fn to_ui() -> Vec<ToUi> {
    let message = |answer| ToUi::Sprint {
        ask: 1,
        answer: Box::new(answer),
    };
    sprint_answers().into_iter().map(message).collect()
}
