//! What the user hears of services that want no requests for a while.

use jiff::Timestamp;
use jiff::tz::TimeZone;

use super::{App, Engine};
use crate::domain::Pause;
use crate::ui::text::clean;

impl App {
    /// One line for each pause that ends at a known time. The others end with
    /// what the user does, which the problems of the engine tell.
    pub(super) fn pauses(&self) -> Vec<String> {
        let pauses = self.snapshot.iter().flat_map(|s| &s.pauses);
        let lines = pauses.filter_map(|pause| line(pause, self.drawn_at.get(), &self.time_zone));
        lines.collect()
    }

    /// The answer to a sync by hand that has to wait.
    pub(super) fn say_when_it_syncs(&mut self) {
        let pauses = self.pauses();
        if self.engine == Engine::Connected && !pauses.is_empty() {
            let text = format!("{} The sync waits until then.", pauses.join(" "));
            self.messages.inform(&text);
        }
    }
}

/// Whether nobody asks the service now. The engine may tell of the end later.
pub(super) fn is_on(pause: &Pause, now: Timestamp) -> bool {
    pause.until.is_none_or(|until| until > now)
}

fn line(pause: &Pause, now: Timestamp, time_zone: &TimeZone) -> Option<String> {
    let until = pause
        .until
        .filter(|_| is_on(pause, now))?
        .to_zoned_datetime(time_zone.clone());
    let is_today = until.date() == now.to_zoned_datetime(time_zone.clone()).date();
    let day = if is_today { "" } else { "%-d %b, " };
    let service = clean(&pause.service);
    Some(if pause.is_shortened {
        let time = until.strftime(&format!("{day}%H:%M")).to_string();
        format!("cruisectl asks {service} again at {time}.")
    } else {
        let time = until.strftime(&format!("{day}%H:%M:%S")).to_string();
        format!("{service} wants no requests before {time}.")
    })
}
