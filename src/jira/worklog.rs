//! Logs time.

use std::time::Duration;

use jiff::ZonedDateTime;
use reqwest::Method;
use serde_json::{Value, json};
use tokio::time::timeout;

use super::client::Client;
use super::comment::mark;
use super::create::MARK;
use super::details::path;
use super::memory::Memory;
use super::post_text::post_text;
use super::writer::Writer;
use crate::domain::WorkDay;
use crate::ports::{NotPosted, PortError, Posted, WorkEntry};

const CONFIGURATION: &str = "/rest/api/3/configuration";
pub(super) const TIME_IS_OFF: &str = "Time tracking is turned off in this Jira.";

/// So long at most, a story waits for this.
const PATIENCE: Duration = Duration::from_secs(1);

/// How this site tracks time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Tracking {
    Off,
    /// `None` if the site doesn't say how long a day is.
    On(Option<WorkDay>),
}

impl Writer<'_> {
    pub(super) async fn log_work(&self, entry: &WorkEntry) -> Result<Posted, NotPosted> {
        let path = format!("{}/worklog", path(&entry.key)?);
        let prepared = async {
            let mut body = json!({
                "started": started(&entry.started),
                "timeSpentSeconds": entry.minutes * 60,
                "properties": [mark(MARK, entry.mark)],
            });
            if !entry.text.trim().is_empty() {
                let text = post_text(&entry.text, &entry.people, None);
                body["comment"] = text.map_err(PortError::Refused)?.body;
            }
            Ok(Ok(body))
        };
        // As in Jira: the time comes off the remaining estimate.
        let query = [("adjustEstimate", "auto")];
        self.send_post(prepared, (Method::POST, &path, &query))
            .await?;
        Ok(Posted::AsSaid)
    }
}

/// The only form that Jira takes: with milliseconds, and no colon in the offset.
pub(super) fn started(at: &ZonedDateTime) -> String {
    at.strftime("%Y-%m-%dT%H:%M:%S.%3f%z").to_string()
}

/// For somebody who wants to log time. An administrator can turn it on at any
/// time, so only a yes is remembered.
pub(super) async fn tracking(client: &Client, memory: &Memory) -> Result<Tracking, PortError> {
    if let Some(tracking @ Tracking::On(_)) = memory.tracking() {
        return Ok(tracking);
    }
    let found: Value = client.get(CONFIGURATION, &[]).await?;
    let tracking = tracking_of(&found);
    memory.keep_tracking(tracking);
    Ok(tracking)
}

/// Whether time surely can't be logged. Whoever doesn't know it may try. A story
/// hardly waits for this, and not every story asks.
pub(super) async fn is_off(client: &Client, memory: &Memory) -> bool {
    if memory.wants_tracking() {
        match timeout(PATIENCE, tracking(client, memory)).await {
            Ok(Ok(_)) => {}
            Ok(Err(why)) => tracing::warn!("could not ask whether time is tracked: {why}"),
            Err(_) => tracing::warn!("Jira takes long to say whether time is tracked"),
        }
    }
    memory.tracking() == Some(Tracking::Off)
}

fn tracking_of(found: &Value) -> Tracking {
    let hours = &found["timeTrackingConfiguration"];
    if found["timeTrackingEnabled"] == false {
        return Tracking::Off;
    }
    let minutes = |hours: f64| {
        let minutes = (hours * 60.0).round();
        let is_time = (1.0..=100_000.0).contains(&minutes);
        is_time.then(|| format!("{minutes}").parse().ok())?
    };
    let day = hours["workingHoursPerDay"].as_f64();
    let days = hours["workingDaysPerWeek"].as_f64();
    Tracking::On(day.zip(days).and_then(|(day, days)| {
        Some(WorkDay {
            day: minutes(day)?,
            week: minutes(day * days)?,
        })
    }))
}
