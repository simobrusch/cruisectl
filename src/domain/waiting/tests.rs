//! What waits, and for how long it may.

use jiff::tz::offset;

use super::*;
use crate::domain::fixtures::{alex, at, jonas, lena, pr, remark, review};
use crate::domain::{PrState, Review, Verdict};

fn time(text: &str) -> Timestamp {
    text.parse().expect("a valid time")
}

/// 2026-03-06 is a Friday.
#[test]
fn two_working_days_are_too_long() {
    for (now, limit) in [
        // From Friday noon it takes the rest of Friday, Monday and half of Tuesday.
        ("2026-03-10T12:00:00Z", "2026-03-06T12:00:00Z"),
        ("2026-03-12T09:30:00Z", "2026-03-10T09:30:00Z"),
        ("2026-03-11T00:00:00Z", "2026-03-09T00:00:00Z"),
        // Nothing gets older over the weekend.
        ("2026-03-07T00:00:00Z", "2026-03-05T00:00:00Z"),
        ("2026-03-07T15:00:00Z", "2026-03-05T00:00:00Z"),
        ("2026-03-09T00:00:00Z", "2026-03-05T00:00:00Z"),
        ("2026-03-09T01:00:00Z", "2026-03-05T01:00:00Z"),
    ] {
        let found = too_long_ago(time(now), &TimeZone::UTC);
        assert_eq!(found, time(limit), "at {now}");
    }
}

#[test]
fn a_weekend_is_the_one_of_the_user() {
    // There it is Monday already, at nine.
    let tokyo = TimeZone::fixed(offset(9));
    let now = time("2026-03-09T00:00:00Z");
    assert_eq!(too_long_ago(now, &tokyo), time("2026-03-05T00:00:00Z"));
    // And there it is still Sunday.
    let west = TimeZone::fixed(offset(-8));
    assert_eq!(too_long_ago(now, &west), time("2026-03-05T08:00:00Z"));
}

#[test]
fn a_pr_waits_for_reviews_and_for_answers_to_people() {
    let given = |verdict| Review {
        verdict,
        ..review(jonas(), 1)
    };
    let mut of_ai = remark(jonas(), 3);
    of_ai.from_ai = true;
    let mut answered = remark(lena(), 4);
    answered.open = false;
    let waiting = Pr {
        reviewers: vec![
            given(Verdict::Approved),
            given(Verdict::ChangesRequested),
            Review {
                asked: None,
                ..review(alex(), 2)
            },
            review(lena(), 20),
        ],
        remarks: Some(vec![of_ai, answered, remark(lena(), 10)]),
        updated: at(30),
        ..pr(1)
    };
    assert_eq!(waiting.waits(), [at(20), at(10)]);

    let merged = Pr {
        state: PrState::Merged(at(40)),
        ..waiting
    };
    assert!(merged.waits().is_empty());
}

/// Nobody has read when they began, but it was not after the last change.
#[test]
fn unread_threads_wait_at_least_since_the_last_change() {
    let with_open = |open_threads| Pr {
        remarks: None,
        open_threads,
        updated: at(30),
        ..pr(1)
    };
    assert_eq!(with_open(Some(2)).waits(), [at(30)]);
    assert!(with_open(Some(0)).waits().is_empty());
    assert!(with_open(None).waits().is_empty());
}
