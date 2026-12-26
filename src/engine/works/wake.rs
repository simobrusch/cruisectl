//! Lets time pass for the works, and gives agents to those that wait for one.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::oneshot;
use tokio::time::{MissedTickBehavior, interval};

use super::drive::{Mail, Said};
use super::shelf::Hub;
use crate::domain::work::{Event, Work, WorkId, may_start};

const MINUTE: Duration = Duration::from_secs(60);

pub(super) async fn wake(hub: Arc<Hub>) {
    let mut changed = hub.changed.subscribe();
    let mut minutes = interval(MINUTE);
    minutes.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            () = hub.closing.cancelled() => return,
            _ = minutes.tick() => {
                for state in hub.states() {
                    send(&hub, state.saved.work.id, Event::Time, None);
                }
            }
            result = changed.changed() => if result.is_err() {
                return;
            },
        }
        changed.borrow_and_update();
        give_agents(&hub).await;
    }
}

/// Starts all that may start now. One that couldn't be saved gets another try
/// when anything is new.
async fn give_agents(hub: &Hub) {
    let saved = hub.works_in_use();
    let works: Vec<Work> = saved.iter().map(|saved| saved.work.clone()).collect();
    let script = &hub.outside.script;
    let settings = hub.settings();
    // A mistake in there would stop this for all works, and nobody would notice.
    let program = |work: &Work, step| {
        let saved = saved.iter().find(|saved| saved.work.id == work.id)?;
        catch_unwind(AssertUnwindSafe(|| script.program(saved, step, &settings))).ok()
    };
    for id in may_start(&works, &hub.queue(), &settings.limits, program) {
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
        let _ = mail.send(Mail {
            event,
            done,
            said: Said::Nothing,
        });
    }
}
