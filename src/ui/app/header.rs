//! What the header says about the sprint and the data.

use jiff::{Timestamp, tz::TimeZone};
use ratatui::text::{Line, Span};

use super::pauses::is_on;
use crate::domain::Snapshot;
use crate::ui::screens::View;
use crate::ui::text::{clean, fit};

const GAP: &str = "   ";

/// The sprint for the left edge and the counters for the right one. Together
/// with a gap they fit into `width`, because a long sprint name is cut.
pub(super) fn sprint_and_counters(view: &View, width: u16) -> (Line<'static>, Line<'static>) {
    let right = counters(view);
    let theme = view.theme;
    let demo = view.snapshot.demo.then(|| {
        let badge = Span::styled(" DEMO ", theme.warning().bold().reversed());
        [badge, Span::raw(GAP)]
    });
    let (name, days) = sprint(view.snapshot, view.now);
    let mut left: Vec<Span> = demo.into_iter().flatten().collect();
    let days = days.map(|days| Span::styled(format!("{GAP}{days}"), theme.dim()));
    let used: usize = left.iter().chain(&days).map(Span::width).sum();
    let room = usize::from(width).saturating_sub(used + right.width() + GAP.len());
    left.push(Span::styled(fit(&name, room), theme.title()));
    left.extend(days);
    (Line::from(left), right)
}

fn counters(view: &View) -> Line<'static> {
    let work = view.work;
    let theme = view.theme;
    let need = if work.needs_you.len() == 1 {
        "needs you"
    } else {
        "need you"
    };
    let counters = [
        (work.needs_you.len(), need, theme.danger()),
        (work.agents_working.len(), "working", theme.active()),
        (work.waiting.len(), "waiting", theme.dim()),
    ];
    // Before the first sync, a zero is not known to be true.
    let is_synced = view.snapshot.synced_at.is_some();
    let counters = counters.into_iter();
    let counters = counters.filter(|(count, _, _)| is_synced || *count > 0);
    let mut spans = Vec::new();
    for (index, (count, what, style)) in counters.enumerate() {
        // Nothing to do is no reason to shout.
        let style = if count == 0 { theme.dim() } else { style };
        if index > 0 {
            spans.push(Span::raw(GAP));
        }
        spans.push(Span::styled(format!("{count} {what}"), style));
    }
    Line::from(spans)
}

fn sprint(s: &Snapshot, now: Timestamp) -> (String, Option<String>) {
    let Some(sprint) = s.sprints.iter().find(|sprint| sprint.active) else {
        // Without a sync nobody knows.
        let name = if s.synced_at.is_some() && s.board.has_sprints() {
            "No active sprint"
        } else {
            ""
        };
        return (name.into(), None);
    };
    // The end of a sprint is in UTC too, so the difference is never off by one.
    let today = now.to_zoned_datetime(TimeZone::UTC).date();
    let left = sprint
        .ends
        .map(|ends| match ends.duration_since(today).as_hours() / 24 {
            ..0 => "ended".to_string(),
            0 => "last day".to_string(),
            1 => "1 day left".to_string(),
            days => format!("{days} days left"),
        });
    (clean(&sprint.name), left)
}

/// How old the data is, and whether nobody asks Jira for newer data now.
pub(super) fn age(view: &View) -> String {
    let mut pauses = view.snapshot.pauses.iter();
    let is_paused = pauses.any(|pause| pause.service == "Jira" && is_on(pause, view.now));
    let state = if is_paused { "paused, " } else { "" };
    let Some(synced) = view.snapshot.synced_at else {
        return format!("{state}not synced yet");
    };
    // The clock may have been set back.
    let seconds = view.now.duration_since(synced).as_secs().max(0);
    let age = match seconds {
        0..60 => format!("{seconds}s"),
        60..3600 => format!("{}m", seconds / 60),
        3600..86400 => format!("{}h", seconds / 3600),
        _ => format!("{}d", seconds / 86400),
    };
    format!("{state}synced {age} ago")
}
