//! Which pull requests have waited too long for somebody.

use jiff::civil::Weekday;
use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp};

use super::{Pr, Verdict};

/// How long a review or an answer may take. Weekends don't count.
pub const LONGEST_WAIT: SignedDuration = SignedDuration::from_hours(48);

/// Whoever waits since before this has waited too long. Which days are a weekend
/// depends on where the user is.
pub fn too_long_ago(now: Timestamp, zone: &TimeZone) -> Timestamp {
    let mut left = LONGEST_WAIT;
    let mut end = now;
    // Day by day into the past. That always ends after a few days.
    while let Some((start, is_weekend)) = day_before(end, zone) {
        if !is_weekend {
            let time = end.duration_since(start);
            if time >= left {
                return end - left;
            }
            left -= time;
        }
        end = start;
    }
    end
}

/// The start of the day that `end` belongs to or ends, and whether that day is part
/// of a weekend. `None` only at the beginning of all time.
fn day_before(end: Timestamp, zone: &TimeZone) -> Option<(Timestamp, bool)> {
    let last = end.checked_sub(SignedDuration::from_nanos(1)).ok()?;
    let last = last.to_zoned_datetime(zone.clone());
    let start = last.start_of_day().ok()?.timestamp();
    let is_weekend = matches!(last.weekday(), Weekday::Saturday | Weekday::Sunday);
    Some((start, is_weekend))
}

impl Pr {
    /// Since when somebody was asked for a review or an answer and hasn't given it.
    /// What waits at an unknown time is left out.
    pub fn waits(&self) -> Vec<Timestamp> {
        if !self.is_open() {
            return Vec::new();
        }
        let asked = self.reviewers.iter();
        let asked = asked.filter(|review| review.verdict == Verdict::Waiting);
        let remarks = self.remarks.iter().flatten();
        let remarks = remarks.filter(|remark| remark.open && !remark.from_ai);
        let unread = self.unread_threads().map(|_| self.updated);
        asked
            .filter_map(|review| review.asked)
            .chain(remarks.map(|remark| remark.at))
            .chain(unread)
            .collect()
    }
}

#[cfg(test)]
mod tests;
