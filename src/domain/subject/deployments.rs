//! What a run waits for before it goes on.

use serde::{Deserialize, Serialize};

use crate::clean::clean;
use crate::domain::Sha;

const MINUTES_OF_AN_HOUR: u32 = 60;
const MINUTES_OF_A_DAY: u32 = 24 * MINUTES_OF_AN_HOUR;

/// All of it is about the same attempt.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Deployments {
    /// The attempt that GitHub has now. A decision about another one counts for
    /// nothing.
    pub attempt: u32,
    /// The commit that would go out.
    pub head: Sha,
    /// The first line of its message, or nothing if GitHub doesn't name it.
    pub title: String,
    /// Who started this attempt. `None` if it is unknown.
    pub started_by: Option<String>,
    /// Whether that was the user.
    pub is_mine: bool,
    pub waiting: Vec<Deployment>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Deployment {
    pub environment: u64,
    pub name: String,
    /// `None` if it is unknown.
    pub may_approve: Option<bool>,
    /// The people or teams who can approve it. Without any, it waits for a timer
    /// or for something outside GitHub.
    pub reviewers: Vec<String>,
    /// The minutes that the environment always waits.
    pub wait_minutes: u32,
}

impl Deployment {
    /// Why the user can't approve or reject it, or `None` if nothing is known to
    /// speak against it. `is_mine` is whether they started the run.
    pub fn refusal(&self, is_mine: bool) -> Option<String> {
        let name = clean(&self.name);
        if self.reviewers.is_empty() {
            return Some(match self.timer() {
                Some(timer) => format!(
                    "Nobody has to approve \"{name}\". Its timer of {timer} decides, and perhaps \
                     a rule outside GitHub."
                ),
                None => format!(
                    "Nobody can approve \"{name}\" here. A rule outside GitHub decides about it."
                ),
            });
        }
        if self.may_approve != Some(false) {
            return None;
        }
        let perhaps = if is_mine {
            ", perhaps because you started this run"
        } else {
            ""
        };
        let reviewers: Vec<_> = self.reviewers.iter().map(|name| clean(name)).collect();
        Some(format!(
            "You may not decide about \"{name}\"{perhaps}. Its reviewers are {}.",
            reviewers.join(", ")
        ))
    }

    /// How long its timer runs, if it has one.
    pub fn timer(&self) -> Option<String> {
        let (count, unit) = match self.wait_minutes {
            0 => return None,
            minutes if minutes % MINUTES_OF_A_DAY == 0 => (minutes / MINUTES_OF_A_DAY, "day"),
            minutes if minutes % MINUTES_OF_AN_HOUR == 0 => (minutes / MINUTES_OF_AN_HOUR, "hour"),
            minutes => (minutes, "minute"),
        };
        let plural = if count == 1 { "" } else { "s" };
        Some(format!("{count} {unit}{plural}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn production() -> Deployment {
        Deployment {
            environment: 5,
            name: "production".into(),
            may_approve: Some(true),
            reviewers: vec!["alex".into(), "lena".into()],
            wait_minutes: 0,
        }
    }

    #[test]
    fn a_reviewer_may_answer_also_with_a_timer() {
        let timer = |wait_minutes| Deployment {
            wait_minutes,
            ..production()
        };
        assert_eq!(timer(0).refusal(false), None);
        assert_eq!(timer(30).refusal(true), None);
    }

    /// GitHub has the last word then.
    #[test]
    fn a_right_that_nobody_knows_is_no_refusal() {
        let unknown = Deployment {
            may_approve: None,
            ..production()
        };
        assert_eq!(unknown.refusal(false), None);
    }

    /// Whatever GitHub says about the right, since nobody is asked.
    #[test]
    fn a_timer_is_no_approval() {
        for may_approve in [Some(true), Some(false), None] {
            let nobody = |wait_minutes| Deployment {
                may_approve,
                reviewers: Vec::new(),
                wait_minutes,
                ..production()
            };
            assert_eq!(
                nobody(30).refusal(false).as_deref(),
                Some(
                    "Nobody has to approve \"production\". Its timer of 30 minutes decides, \
                     and perhaps a rule outside GitHub."
                )
            );
            assert_eq!(
                nobody(0).refusal(false).as_deref(),
                Some(
                    "Nobody can approve \"production\" here. A rule outside GitHub decides \
                     about it."
                )
            );
        }
    }

    #[test]
    fn i_may_not_approve_my_own() {
        let others = Deployment {
            may_approve: Some(false),
            ..production()
        };
        assert_eq!(
            others.refusal(true).as_deref(),
            Some(
                "You may not decide about \"production\", perhaps because you started this run. \
                 Its reviewers are alex, lena."
            )
        );
        assert_eq!(
            others.refusal(false).as_deref(),
            Some("You may not decide about \"production\". Its reviewers are alex, lena.")
        );
    }

    #[test]
    fn a_long_wait_is_easy_to_read() {
        for (wait_minutes, expected) in [
            (0, None),
            (1, Some("1 minute")),
            (30, Some("30 minutes")),
            (60, Some("1 hour")),
            (90, Some("90 minutes")),
            (180, Some("3 hours")),
            (43_200, Some("30 days")),
        ] {
            let deployment = Deployment {
                wait_minutes,
                ..production()
            };
            assert_eq!(deployment.timer().as_deref(), expected);
        }
    }
}
