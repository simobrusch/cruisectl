//! Time spent, as people write it.

use super::WorkDay;

/// Nobody logs more than this at once: it's a typing mistake.
const MOST_WEEKS: u32 = 52;
const HOUR: u32 = 60;

/// The whole minutes of a text such as `1h 30m`, `1.5h` or `2d`. Days and weeks
/// are those of the site.
pub fn work_minutes(text: &str, day: Option<WorkDay>) -> Result<u32, String> {
    let text = text.trim().to_lowercase();
    if text.is_empty() {
        return Err("Say how long it took, such as 1h 30m.".into());
    }
    let mut minutes = 0.0;
    let mut rest = text.as_str();
    while !rest.is_empty() {
        let end = rest.find(|c: char| !c.is_ascii_digit() && !".,".contains(c));
        let (number, after) = rest.split_at(end.unwrap_or(rest.len()));
        let value: f64 = number.replace(',', ".").parse().map_err(|_| odd(&text))?;
        // A thousand in one country, and one in another.
        let behind = number.split_once(['.', ',']);
        if behind.is_some_and(|(_, digits)| digits.len() >= 3) {
            return Err(format!(
                "\"{number}\" can mean two things. Write it without a comma or point, such as 90m."
            ));
        }
        let after = after.trim_start();
        let end = after.find(|c: char| !c.is_alphabetic());
        let (unit, next) = after.split_at(end.unwrap_or(after.len()));
        minutes += value * f64::from(length(unit, day).ok_or_else(|| odd(&text))??);
        rest = next.trim_start();
    }
    whole(minutes, day)
}

/// The minutes of a unit, `None` if there is no such unit.
fn length(unit: &str, day: Option<WorkDay>) -> Option<Result<u32, String>> {
    let of_day = |pick: fn(WorkDay) -> u32| {
        day.map(pick).ok_or_else(|| {
            "cruisectl doesn't know how long a day of work is here. Write it in hours.".into()
        })
    };
    Some(match unit {
        "m" | "min" | "mins" | "minute" | "minutes" => Ok(1),
        "h" | "hour" | "hours" => Ok(HOUR),
        "d" | "day" | "days" => of_day(|day| day.day),
        "w" | "week" | "weeks" => of_day(|day| day.week),
        _ => return None,
    })
}

fn whole(minutes: f64, day: Option<WorkDay>) -> Result<u32, String> {
    let week = day.map_or(7 * 24 * HOUR, |day| day.week.max(1));
    if minutes > f64::from(week * MOST_WEEKS) {
        return Err("That is more than a year. Check the time.".into());
    }
    let rounded = minutes.round();
    if (minutes - rounded).abs() > 1e-6 {
        return Err("Jira only knows whole minutes. Write it in minutes, such as 50m.".into());
    }
    if rounded < 1.0 {
        return Err("Jira takes no less than a minute.".into());
    }
    // A text is exact, and the number is small and whole.
    format!("{rounded}").parse().map_err(|_| odd("this"))
}

fn odd(text: &str) -> String {
    format!("\"{text}\" is no time. Write it like 1h 30m, 45m or 2d.")
}

/// Such as `1h 30m`. Days would mean something else at each site.
pub fn work_time(minutes: u32) -> String {
    match (minutes / HOUR, minutes % HOUR) {
        (0, minutes) => format!("{minutes}m"),
        (hours, 0) => format!("{hours}h"),
        (hours, minutes) => format!("{hours}h {minutes}m"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: WorkDay = WorkDay {
        day: 450,
        week: 1800,
    };

    #[test]
    fn time_is_read_as_people_write_it() {
        for (text, minutes) in [
            ("1h 30m", 90),
            ("1h30m", 90),
            ("1.5h", 90),
            ("1,5 h", 90),
            ("90 min", 90),
            ("45m", 45),
            ("1d", 450),
            ("0.5D", 225),
            ("1w 1d", 2250),
        ] {
            assert_eq!(work_minutes(text, Some(DAY)), Ok(minutes), "{text}");
        }
    }

    #[test]
    fn a_time_that_is_not_clear_is_refused() {
        for (text, why) in [
            ("", "Say how long"),
            ("90", "is no time"),
            ("1h 30", "is no time"),
            ("h", "is no time"),
            ("-1h", "is no time"),
            ("1.2.3h", "is no time"),
            ("2 moons", "is no time"),
            ("1,000m", "can mean two things"),
            ("1.000h", "can mean two things"),
            ("1h 1.500m", "can mean two things"),
            ("0m", "no less than a minute"),
            ("0.01h", "whole minutes"),
            ("9999w", "more than a year"),
        ] {
            let error = work_minutes(text, Some(DAY)).expect_err(text);
            assert!(error.contains(why), "{text}: {error}");
        }
    }

    #[test]
    fn without_the_day_of_the_site_only_hours_count() {
        assert_eq!(work_minutes("2h", None), Ok(120));
        let error = work_minutes("1d", None).expect_err("a day");
        assert!(error.contains("Write it in hours"), "{error}");
    }

    #[test]
    fn a_time_is_shown_in_hours_and_minutes() {
        assert_eq!(
            [45, 60, 90, 450].map(work_time),
            ["45m", "1h", "1h 30m", "7h 30m"]
        );
    }
}
