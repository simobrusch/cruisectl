//! Lets time pass for the works, and gives agents to those that wait for one.

use std::sync::Arc;
use std::time::Duration;

use tokio::sync::oneshot;
use tokio::time::{MissedTickBehavior, interval};

use super::drive::Mail;
use super::shelf::Hub;
use crate::domain::work::{Event, Work, WorkId, may_start};

const MINUTE: Duration = Duration::from_secs(60);

pub(super) async fn wake(hub: Arc<Hub>) {
    let mut changed = hub.changed.subscribe();
    let mut minutes = interval(MINUTE);
    minutes.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        let is_minute = tokio::select! {
            () = hub.closing.cancelled() => return,
            _ = minutes.tick() => true,
            result = changed.changed() => match result {
                Ok(()) => false,
                Err(_) => return,
            },
        };
        if is_minute {
            for state in hub.states() {
                send(&hub, state.saved.work.id, Event::Time, None);
            }
        }
        changed.borrow_and_update();
        give_agents(&hub, is_minute).await;
    }
}

/// Starts all that may start now. One that couldn't be saved gets another try
/// once a minute.
async fn give_agents(hub: &Hub, is_minute: bool) {
    let states = hub.states();
    let works: Vec<Work> = states
        .iter()
        .map(|state| state.saved.work.clone())
        .collect();
    let script = &hub.outside.script;
    let limits = hub.settings().limits;
    let program = |work: &Work, step| script.program(work, step);
    let in_trouble = |id: &WorkId| {
        let mut states = states.iter();
        states.any(|state| state.saved.work.id == *id && state.trouble.is_some())
    };
    for id in may_start(&works, &hub.queue(), &limits, program) {
        if !is_minute && in_trouble(&id) {
            continue;
        }
        // The next look counts only the agents that are saved, so each has to be
        // there before it.
        let (done, saved) = oneshot::channel();
        send(hub, id, Event::Start, Some(done));
        let _ = saved.await;
    }
}

fn send(hub: &Hub, id: WorkId, event: Event, done: Option<oneshot::Sender<Result<(), String>>>) {
    if let Some(mail) = hub.mail_of(id) {
        // Without a driver, the engine is about to end.
        let _ = mail.send(Mail { event, done });
    }
}
