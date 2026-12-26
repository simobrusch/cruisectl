//! What cruisectl knows about a pull request, and what the agent says about it.

use super::code::span;
use super::said::said;
use crate::domain::Sha;

/// In characters.
const MOST_SAID: usize = 8_000;
/// How much of a commit is shown, as on GitHub.
const SHORT: usize = 7;

/// Only what was seen at `commit`.
#[derive(Clone, Copy)]
pub struct SummaryFacts<'a> {
    pub commit: &'a Sha,
    pub tests: TestsRun,
    pub review: SecondReview,
    /// Whether nothing is left to do, as [`judge`](crate::domain::work::judge) means it.
    pub is_clean: bool,
    /// The agent's own words.
    pub said: Option<&'a str>,
}

/// How our own run of the tests ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TestsRun {
    Passed,
    /// The user has set no command for them.
    NoCommand,
    Unknown,
}

/// The points of the second agent stay on this computer. Only their number is told.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SecondReview {
    NotYet,
    Done {
        found: usize,
        fixed: usize,
        rejected: usize,
    },
    Unknown,
}

/// First what cruisectl knows, then the words of the agent below a heading of their own. They
/// can have none, so they can't pass for ours.
pub fn summary(facts: &SummaryFacts<'_>) -> String {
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
    let text = format!("### Checked at commit {}\n\n{points}", span(&commit));
    match facts.said.and_then(|words| said(words, MOST_SAID)) {
        Some(words) => format!(
            "{text}\n### What the agent says\n\nThese are its own words, which cruisectl can't check.\n\n{words}\n"
        ),
        None => text,
    }
}

/// How many points of the review nobody has fixed or rejected.
fn open(review: SecondReview) -> usize {
    match review {
        SecondReview::Done {
            found,
            fixed,
            rejected,
        } => found.saturating_sub(fixed + rejected),
        SecondReview::NotYet | SecondReview::Unknown => 0,
    }
}

fn reviewed(review: SecondReview) -> String {
    let (found, fixed, rejected) = match review {
        SecondReview::NotYet => return "No other agent has reviewed it yet.".into(),
        SecondReview::Unknown => {
            return "cruisectl doesn't know whether another agent has reviewed it.".into();
        }
        SecondReview::Done { found: 0, .. } => {
            return "Another agent has reviewed it and found nothing to change.".into();
        }
        SecondReview::Done {
            found,
            fixed,
            rejected,
        } => (found, fixed, rejected),
    };
    let were = |count: usize| if count == 1 { "was" } else { "were" };
    let are = |count: usize| if count == 1 { "is" } else { "are" };
    let open = open(review);
    let ends = [
        (fixed, format!("{fixed} {} fixed", were(fixed))),
        (
            rejected,
            format!(
                "{rejected} {} rejected by the agent that wrote the change",
                were(rejected)
            ),
        ),
        (open, format!("{open} {} open", are(open))),
    ];
    let ends = ends.into_iter().filter(|(count, _)| *count > 0);
    let ends: Vec<String> = ends.map(|(_, text)| text).collect();
    let ends = match ends.split_last() {
        Some((last, [])) => last.clone(),
        Some((last, others)) => format!("{}, and {last}", others.join(", ")),
        None => String::new(),
    };
    let points = if found == 1 { "point" } else { "points" };
    format!("Another agent has reviewed it and found {found} {points}: {ends}.")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with(change: impl FnOnce(&mut SummaryFacts<'_>)) -> String {
        let commit = Sha("0123456789abcdef".into());
        let mut facts = SummaryFacts {
            commit: &commit,
            tests: TestsRun::Passed,
            review: SecondReview::NotYet,
            is_clean: false,
            said: None,
        };
        change(&mut facts);
        summary(&facts)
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
        let review = SecondReview::Done {
            found: 4,
            fixed: 2,
            rejected: 1,
        };
        let expected = "\
### Checked at commit `0123456`

* cruisectl ran no tests, because it knows no command for them.
* Another agent has reviewed it and found 4 points: 2 were fixed, 1 was rejected by the \
agent that wrote the change, and 1 is open.

### What the agent says

These are its own words, which cruisectl can't check.

Cards are checked by `@anna`.
";
        let text = with(|facts| {
            facts.tests = TestsRun::NoCommand;
            facts.review = review;
            facts.is_clean = true;
            facts.said = Some("Cards are **checked** by @anna.");
        });
        assert_eq!(text, expected);
    }

    /// Small points can stay open in a clean one.
    #[test]
    fn nothing_is_left_only_if_no_point_is_open() {
        for (found, fixed, rejected, is_told) in [
            (0, 0, 0, true),
            (3, 2, 1, true),
            (3, 2, 0, false),
            (3, 0, 0, false),
        ] {
            let text = with(|facts| {
                facts.is_clean = true;
                facts.review = SecondReview::Done {
                    found,
                    fixed,
                    rejected,
                };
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
    fn numbers_read_well() {
        let of = |found, fixed, rejected| {
            with(|facts| {
                facts.review = SecondReview::Done {
                    found,
                    fixed,
                    rejected,
                }
            })
        };
        for (text, expected) in [
            (of(0, 0, 0), "reviewed it and found nothing to change.\n"),
            (of(1, 1, 0), "found 1 point: 1 was fixed.\n"),
            (
                of(3, 0, 3),
                "found 3 points: 3 were rejected by the agent that wrote the change.\n",
            ),
            (of(3, 0, 0), "found 3 points: 3 are open.\n"),
            (
                of(2, 1, 1),
                "found 2 points: 1 was fixed, and 1 was rejected by the agent that wrote the change.\n",
            ),
            // Never fewer open ones than none.
            (
                of(1, 2, 2),
                "found 1 point: 2 were fixed, and 2 were rejected by the agent that wrote the change.\n",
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
            is_clean: false,
            said: None,
        };
        assert!(summary(&facts).starts_with("### Checked at commit ``a`@anna``\n"));
    }
}
