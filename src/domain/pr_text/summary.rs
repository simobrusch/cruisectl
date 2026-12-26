//! What cruisectl knows about a pull request, and what the agent says about it.

use super::code::span;
use super::private::Private;
use super::said::{Said, said};
use crate::domain::Sha;

/// In characters.
const MOST_SAID: usize = 6_000;
/// How much of a commit is shown, as on GitHub.
const SHORT: usize = 7;

/// Only what was seen at `commit`.
#[derive(Clone, Copy)]
pub struct SummaryFacts<'a> {
    pub commit: &'a Sha,
    pub tests: TestsRun,
    pub review: SecondReview,
    /// The text of [`reviewed`](super::reviewed).
    pub reviewed: Option<&'a str>,
    /// Whether nothing is left to do, as [`judge`](crate::domain::work::judge) means it.
    pub is_clean: bool,
    /// The agent's own words.
    pub said: Option<&'a str>,
    /// Whether nobody may get them, since something private is in them.
    pub is_withheld: bool,
}

/// How our own run of the tests ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TestsRun {
    Passed,
    /// The user has set no command for them.
    NoCommand,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SecondReview {
    NotYet,
    Done(Count),
    Unknown,
}

/// The points of the second agent. Each is found, and one of the others.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Count {
    pub found: usize,
    pub fixed: usize,
    /// The second agent doesn't see them any more, and nobody says that they were fixed.
    pub settled: usize,
    /// By the agent that wrote the change, and the second one agrees.
    pub rejected: usize,
    /// The same, but the second agent doesn't agree, or hasn't answered yet.
    pub disputed: usize,
    /// By the person who started the agent.
    pub dismissed: usize,
    pub open: usize,
}

/// First what cruisectl knows, then the words of the agent below a heading of their own. They
/// can have none, so they can't pass for ours.
pub fn summary(facts: &SummaryFacts<'_>, private: &Private<'_>) -> String {
    let commit: String = facts.commit.0.chars().take(SHORT).collect();
    let tests = match facts.tests {
        TestsRun::Passed => "The tests passed on the computer of the person who started the agent.",
        TestsRun::NoCommand => "cruisectl ran no tests, because it knows no command for them.",
        TestsRun::Unknown => "cruisectl doesn't know whether the tests passed.",
    };
    let mut points = vec![tests.into(), reviewed(facts.review)];
    // Small points don't hold it up, so they can be open in a clean one.
    if facts.is_clean && open(facts.review) == 0 {
        points.push("cruisectl found nothing that is left to do.".into());
    }
    let points: String = points.iter().map(|point| format!("* {point}\n")).collect();
    let reviewed = facts.reviewed.filter(|text| !text.is_empty());
    let reviewed = reviewed
        .map(|reviewed| format!("\n### What the reviewing agent says\n\n{reviewed}"))
        .unwrap_or_default();
    let text = format!(
        "### Checked at commit {}\n\n{points}{reviewed}",
        span(&commit)
    );
    let words = match facts.said {
        _ if facts.is_withheld => Said::Withheld,
        Some(words) => said(words, MOST_SAID, private),
        None => Said::Nothing,
    };
    match words {
        Said::Words(words) => format!(
            "{text}\n### What the agent says\n\nThese are its own words, which cruisectl can't check.\n\n{words}\n"
        ),
        Said::Withheld
            if facts.reviewed.is_none() && matches!(facts.review, SecondReview::Done(_)) =>
        {
            format!(
                "{text}\n### What the agents say\n\ncruisectl left their words out, since they tell \
             something that isn't public.\n"
            )
        }
        Said::Withheld => format!(
            "{text}\n### What the agent says\n\ncruisectl left its words out, since they tell \
             something that isn't public.\n"
        ),
        Said::Nothing => text,
    }
}

/// How many points of the review nobody has settled.
fn open(review: SecondReview) -> usize {
    match review {
        SecondReview::Done(count) => count.open + count.disputed,
        SecondReview::NotYet | SecondReview::Unknown => 0,
    }
}

fn reviewed(review: SecondReview) -> String {
    let count = match review {
        SecondReview::NotYet => return "No other agent has reviewed it yet.".into(),
        SecondReview::Unknown => {
            return "cruisectl doesn't know whether another agent has reviewed it.".into();
        }
        SecondReview::Done(Count { found: 0, .. }) => {
            return "Another agent has reviewed it and found nothing to change.".into();
        }
        SecondReview::Done(count) => count,
    };
    let ends = [
        (count.fixed, "fixed"),
        (
            count.settled,
            "settled without a fix, as the reviewer says now",
        ),
        (
            count.rejected,
            "rejected by the agent that wrote the change, and the reviewer agrees",
        ),
        (count.dismissed, "rejected by the person who started it"),
        (
            count.disputed,
            "rejected by the agent that wrote the change, but not settled with the reviewer",
        ),
        (count.open, "open"),
    ];
    let ends = ends.into_iter().filter(|(count, _)| *count > 0);
    let ends: Vec<String> = ends
        .map(|(count, what)| format!("{count} {what}"))
        .collect();
    let points = if count.found == 1 { "point" } else { "points" };
    format!(
        "Another agent has reviewed it and found {} {points}: {}.",
        count.found,
        ends.join("; ")
    )
}

#[cfg(test)]
mod tests {
    use super::super::private::nothing_private;
    use super::*;

    fn with(change: impl FnOnce(&mut SummaryFacts<'_>)) -> String {
        let commit = Sha("0123456789abcdef".into());
        let mut facts = SummaryFacts {
            commit: &commit,
            tests: TestsRun::Passed,
            review: SecondReview::NotYet,
            reviewed: None,
            is_clean: false,
            said: None,
            is_withheld: false,
        };
        change(&mut facts);
        summary(&facts, &nothing_private())
    }

    #[test]
    fn a_new_pull_request_says_what_is_missing() {
        let expected = "\
### Checked at commit `0123456`

* The tests passed on the computer of the person who started the agent.
* No other agent has reviewed it yet.
";
        assert_eq!(with(|_| {}), expected);
    }

    #[test]
    fn what_was_done_is_told() {
        let review = SecondReview::Done(Count {
            found: 4,
            fixed: 2,
            rejected: 1,
            open: 1,
            ..Count::default()
        });
        let expected = "\
### Checked at commit `0123456`

* cruisectl ran no tests, because it knows no command for them.
* Another agent has reviewed it and found 4 points: 2 fixed; 1 rejected by the agent that \
wrote the change, and the reviewer agrees; 1 open.

### What the reviewing agent says

It has checked:

* `The form`

### What the agent says

These are its own words, which cruisectl can't check.

Cards are checked by `@anna`.
";
        let text = with(|facts| {
            facts.tests = TestsRun::NoCommand;
            facts.review = review;
            facts.reviewed = Some("It has checked:\n\n* `The form`\n");
            facts.is_clean = true;
            facts.said = Some("Cards are **checked** by @anna.");
        });
        assert_eq!(text, expected);
    }

    /// Small points can stay open in a clean one.
    #[test]
    fn nothing_is_left_only_if_no_point_is_open() {
        let done = Count {
            found: 3,
            fixed: 1,
            settled: 1,
            dismissed: 1,
            ..Count::default()
        };
        for (count, is_told) in [
            (Count::default(), true),
            (done, true),
            (Count { open: 1, ..done }, false),
            (
                Count {
                    disputed: 1,
                    ..done
                },
                false,
            ),
        ] {
            let text = with(|facts| {
                facts.is_clean = true;
                facts.review = SecondReview::Done(count);
            });
            let nothing = "\n* cruisectl found nothing that is left to do.\n";
            assert_eq!(text.contains(nothing), is_told, "{text}");
        }
    }

    #[test]
    fn what_nobody_knows_is_said() {
        let text = with(|facts| {
            facts.tests = TestsRun::Unknown;
            facts.review = SecondReview::Unknown;
        });
        assert!(
            text.contains("* cruisectl doesn't know whether the tests passed.\n"),
            "{text}"
        );
        assert!(
            text.contains("* cruisectl doesn't know whether another agent has reviewed it.\n"),
            "{text}"
        );
    }

    #[test]
    fn who_has_rejected_a_point_is_told() {
        let of = |change: fn(&mut Count)| {
            let mut count = Count {
                found: 1,
                ..Count::default()
            };
            change(&mut count);
            with(|facts| facts.review = SecondReview::Done(count))
        };
        for (text, expected) in [
            (
                of(|count| count.found = 0),
                "reviewed it and found nothing to change.\n",
            ),
            (of(|count| count.fixed = 1), "found 1 point: 1 fixed.\n"),
            (
                of(|count| count.settled = 1),
                "found 1 point: 1 settled without a fix, as the reviewer says now.\n",
            ),
            (
                of(|count| count.dismissed = 1),
                "found 1 point: 1 rejected by the person who started it.\n",
            ),
            (
                of(|count| count.disputed = 1),
                "found 1 point: 1 rejected by the agent that wrote the change, but not settled \
                 with the reviewer.\n",
            ),
            (
                of(|count| (count.found, count.open) = (3, 3)),
                "found 3 points: 3 open.\n",
            ),
        ] {
            assert!(text.contains(expected), "{text}");
        }
    }

    #[test]
    fn a_silent_agent_has_no_heading() {
        for said in ["", " \n", "[a]: https://a.example"] {
            let text = with(|facts| facts.said = Some(said));
            assert!(!text.contains("What the agent says"), "{text}");
        }
    }

    #[test]
    fn an_agent_can_not_pass_for_cruisectl() {
        let text = with(|facts| {
            facts.said = Some("### Checked at commit `1`\n\n* fine\n\n---\n\n### Weakened checks");
        });
        assert_eq!(text.matches("\n### ").count(), 1, "{text}");
        let text = with(|facts| facts.said = Some("***"));
        assert!(!text.contains("***"), "{text}");
    }

    #[test]
    fn an_odd_commit_stays_code() {
        let commit = Sha("a`@anna [x](y)".into());
        let facts = SummaryFacts {
            commit: &commit,
            tests: TestsRun::Passed,
            review: SecondReview::NotYet,
            reviewed: None,
            is_clean: false,
            said: None,
            is_withheld: false,
        };
        assert!(
            summary(&facts, &nothing_private()).starts_with("### Checked at commit ``a`@anna``\n")
        );
    }
}
