//! What the user hears about an earlier try before they send the same again.

use jiff::{SignedDuration, Timestamp};

use super::known::Past;
use super::queue::Question;
use super::words::{label, what};
use crate::domain::{Ask, Deed};

const DOUBTFUL_REVIEW: &str = "Nobody knows whether your last review of this arrived. Look at it \
    on GitHub first. If you send this now, some of it may be there twice.";

/// The question with what is known of the same deed from before.
pub fn with_past(question: &Question, deed: &Deed, now: Timestamp) -> Ask {
    let elsewhere = question.doubtful_login.as_ref().map(|name| {
        format!(
            "Nobody knows whether this worked as {name}. Look at it on GitHub first. If you \
             send it now, it may be there twice."
        )
    });
    let warnings = warning(question.past, deed, now)
        .into_iter()
        .chain(elsewhere)
        .chain(question.has_doubtful_review.then(|| DOUBTFUL_REVIEW.into()));
    let warnings: String = warnings.map(|warning| warning + "\n").collect();
    question.ask.clone().map(|text| warnings + &text)
}

fn warning(past: Past, deed: &Deed, now: Timestamp) -> Option<String> {
    let label = label(deed);
    let target = label.target.as_deref().unwrap_or_default();
    let (done, again) = same(deed);
    Some(match past {
        Past::None => return None,
        Past::Unclear => format!(
            "Nobody knows whether this worked the last time: {}, {target}. Look at it on GitHub \
             first. If you send it again, it may happen twice.",
            what(&label)
        ),
        Past::Taken => format!(
            "GitHub has this already and may still do it: {}, {target}. Look at it on GitHub \
             first. If you send it again, it may happen twice.",
            what(&label)
        ),
        Past::JustMade(at) => {
            let ago = ago(now.duration_since(at));
            format!("The same {done} {ago}. {again} again?")
        }
        Past::Worked(at) => {
            let ago = ago(now.duration_since(at));
            format!("Your try {ago} did work. {again} again?")
        }
        Past::OneWorked => {
            format!("One of your tries worked, but nobody knows which one. {again} again?")
        }
    })
}

/// How it reads that the same was done, and that it would be done again.
fn same(deed: &Deed) -> (&'static str, &'static str) {
    match deed {
        Deed::Comment { .. } => ("comment was posted", "Post it"),
        Deed::Reply { .. } => ("answer was posted", "Post it"),
        Deed::Review { .. } => ("review was sent", "Send it"),
        Deed::Start { .. } => ("workflow was started", "Start it"),
        Deed::Deploy { .. } => ("decision was sent", "Send it"),
        _ => ("change was made", "Make it"),
    }
}

fn ago(passed: SignedDuration) -> String {
    let (seconds, minutes, hours) = (passed.as_secs(), passed.as_mins(), passed.as_hours());
    match (hours / 24, hours, minutes, seconds) {
        (.., ..=0, ..=1) => "a moment ago".into(),
        (.., ..=0, _) => format!("{seconds} seconds ago"),
        (.., 1, _) => "a minute ago".into(),
        (_, ..=0, ..) => format!("{minutes} minutes ago"),
        (_, 1, ..) => "an hour ago".into(),
        (..=0, ..) => format!("{hours} hours ago"),
        (1, ..) => "a day ago".into(),
        (days, ..) => format!("{days} days ago"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_time_since_the_same_deed_reads_as_a_person_would_say_it() {
        let after = |seconds| ago(SignedDuration::from_secs(seconds));
        let expected = [
            (-3, "a moment ago"),
            (1, "a moment ago"),
            (10, "10 seconds ago"),
            (59, "59 seconds ago"),
            (60, "a minute ago"),
            (599, "9 minutes ago"),
            (3_600, "an hour ago"),
            (7_200, "2 hours ago"),
            (86_400, "a day ago"),
            (200_000, "2 days ago"),
        ];
        for (seconds, text) in expected {
            assert_eq!(after(seconds), text);
        }
    }
}
