//! How a step of an agent ended.

use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::domain::work::{LimitKind, Spent, StepEnd};

/// What a program tells about itself.
///
/// A command of the agent runs as the same user as its program, so it can write
/// lines in its name. All of this can come from the agent: that it is done, a
/// limit, a missing login, also the price and the number of turns. Only
/// what we did to it is sure: `Stopped`, `Stalled`, `Limit(Time)` and the seconds.
/// So count the steps yourself, and don't let a limit for the money be the only
/// one.
#[derive(Clone, PartialEq)]
pub struct AgentEnd {
    /// `Done` only says that the program ended as it should, so it comes with
    /// `Yield::Nothing`. What the step gives has to be found out. The reason of
    /// a failure is to be shown, but not logged: it can name what a repo adds.
    /// It has no full stop and fits into the question of a work.
    pub end: StepEnd,
    /// Has the shape that the job asked for, as far as the program checked it.
    /// Its texts are safe to show, so one that the agent repeats can differ from
    /// what it was told. Ask for the number of a point, not for its name. There
    /// is none if the step wasn't done.
    pub answer: Option<Value>,
    /// What the agent said last, or else all that it said, or the program's
    /// own error, or what to do if it runs in another way than we asked for.
    /// Safe to show, and not too long.
    pub words: String,
    /// What the agent wanted to do and wasn't allowed to, safe to show.
    pub refused: Vec<String>,
    /// Of this step alone. When a conversation goes on, not each program tells the
    /// price of this part. `spent_since` finds it out.
    pub spent: Spent,
    /// What the price in `spent` is for when a conversation goes on.
    pub price_of: PriceOf,
    /// What the whole conversation has cost so far, as the program says it. It
    /// already has what earlier steps in it cost, so it may not be added up.
    /// `None` if it isn't sure that it has them.
    pub conversation_micro_dollars: Option<u64>,
    /// Whether the next run will surely count on from this total.
    pub is_total_saved: bool,
    /// The program doesn't know the conversation that it should go on with, and
    /// its file is gone. It has to be begun anew, under the same ID.
    pub is_conversation_lost: bool,
    /// The names of the user's own proxies, which the agent doesn't use. Without
    /// them it may not reach its service, so show this.
    pub left_out: Vec<String>,
    /// What to know about the login after this step: that a renewed one was not taken
    /// back, and why. Show it.
    pub about_login: Option<String>,
    /// What it wanted to reach and wasn't allowed to, or couldn't, as short sentences
    /// without a full stop. Show them, since they can explain a failure. The agent can
    /// ask for any name.
    pub blocked: Vec<String>,
    /// Nothing limited the memory of the step, because systemd can't do it here.
    /// Show that.
    pub is_memory_open: bool,
}

/// Leaves out all texts, because they may come from the agent or a repo.
impl fmt::Debug for AgentEnd {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AgentEnd")
            .field("end", &format_args!("{}", kind(&self.end)))
            .field("spent", &self.spent)
            .finish_non_exhaustive()
    }
}

fn kind(end: &StepEnd) -> &'static str {
    match end {
        StepEnd::Done(_) => "Done",
        StepEnd::Failed { .. } => "Failed",
        StepEnd::Limit(_) => "Limit",
        StepEnd::UsageLimit { .. } => "UsageLimit",
        StepEnd::Unreachable => "Unreachable",
        StepEnd::Login(_) => "Login",
        StepEnd::GaveUp(_) => "GaveUp",
        StepEnd::Stalled => "Stalled",
        StepEnd::Stopped => "Stopped",
    }
}

/// `None` if it is no price.
pub(super) fn micro_dollars(dollars: f64) -> Option<u64> {
    // Through a text, because a number can't be converted without a cast that
    // hides what doesn't fit.
    format!("{:.0}", dollars * 1e6).parse().ok()
}

/// What a program tells the price of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PriceOf {
    /// This step alone, also when a conversation goes on.
    Step,
    /// The whole conversation, so it is that of the step only in a new one.
    Conversation,
}

/// What is known about the price of a conversation before a run, in millionths
/// of a dollar.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PriceBefore {
    /// The run began the conversation.
    New,
    /// The next run surely counts on from this total.
    Known(u64),
    /// Also after the user went on with the conversation by hand: what that
    /// cost doesn't belong to the work, but the next total has it.
    Unknown,
}

impl AgentEnd {
    /// Nothing is known but this, because the program didn't run.
    pub(super) fn only(end: StepEnd) -> Self {
        Self {
            end,
            answer: None,
            words: String::new(),
            refused: Vec::new(),
            spent: Spent::default(),
            price_of: PriceOf::Conversation,
            conversation_micro_dollars: None,
            is_total_saved: false,
            is_conversation_lost: false,
            left_out: Vec::new(),
            blocked: Vec::new(),
            about_login: None,
            is_memory_open: false,
        }
    }

    /// What this run has used up. Its price is unknown if it can't be told
    /// surely from that of the conversation.
    #[must_use]
    pub fn spent_since(&self, before: PriceBefore) -> Spent {
        if self.price_of == PriceOf::Step {
            return self.spent;
        }
        let own = self.spent.micro_dollars;
        let price = match before {
            PriceBefore::New => own,
            // With a price of its own, it didn't go on with a conversation. And
            // with a lower total, it didn't count on from the earlier one.
            PriceBefore::Known(earlier) if own.is_none() => self
                .conversation_micro_dollars
                .and_then(|now| now.checked_sub(earlier)),
            _ => None,
        };
        Spent {
            micro_dollars: price,
            is_price_complete: price.is_some(),
            ..self.spent
        }
    }

    /// What is known before the next run in the same conversation.
    #[must_use]
    pub fn price_before_next(&self) -> PriceBefore {
        let was_stopped = matches!(
            self.end,
            StepEnd::Stopped | StepEnd::Stalled | StepEnd::Limit(LimitKind::Time)
        );
        self.conversation_micro_dollars
            .filter(|_| self.is_total_saved && !was_stopped)
            .map_or(PriceBefore::Unknown, PriceBefore::Known)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::Act;
    use crate::domain::work::Yield;

    /// The end of a run that went on with a conversation.
    fn with_total(total: Option<u64>) -> AgentEnd {
        AgentEnd {
            spent: Spent {
                seconds: 7,
                is_price_complete: false,
                ..Spent::default()
            },
            conversation_micro_dollars: total,
            is_total_saved: true,
            ..Act::done().end
        }
    }

    #[test]
    fn a_run_costs_what_the_conversation_gained() {
        let price = |before, now| {
            let spent = with_total(now).spent_since(before);
            assert_eq!(spent.seconds, 7);
            assert_eq!(spent.is_price_complete, spent.micro_dollars.is_some());
            spent.micro_dollars
        };
        assert_eq!(price(PriceBefore::Known(1), Some(4)), Some(3));
        assert_eq!(price(PriceBefore::Known(4), Some(4)), Some(0));
        // It should have counted on from the earlier total, but didn't.
        assert_eq!(price(PriceBefore::Known(4), Some(2)), None);
        assert_eq!(price(PriceBefore::Known(4), None), None);
        assert_eq!(price(PriceBefore::Unknown, Some(4)), None);
        // This run didn't begin the conversation, whatever the caller thinks.
        assert_eq!(price(PriceBefore::New, Some(4)), None);
    }

    #[test]
    fn a_price_of_the_step_alone_counts_whatever_was_before() {
        let spent = Spent {
            micro_dollars: Some(4),
            is_price_complete: false,
            ..Spent::default()
        };
        let end = AgentEnd {
            spent,
            price_of: PriceOf::Step,
            ..with_total(None)
        };
        for before in [
            PriceBefore::New,
            PriceBefore::Known(1),
            PriceBefore::Unknown,
        ] {
            assert_eq!(end.spent_since(before), spent);
        }
    }

    #[test]
    fn the_first_run_has_its_own_price() {
        let spent = Spent {
            micro_dollars: Some(4),
            ..Spent::default()
        };
        let first = AgentEnd {
            spent,
            ..with_total(Some(4))
        };
        assert_eq!(first.spent_since(PriceBefore::New), spent);
        for before in [PriceBefore::Known(1), PriceBefore::Unknown] {
            let spent = first.spent_since(before);
            assert_eq!(
                (spent.micro_dollars, spent.is_price_complete),
                (None, false)
            );
        }
    }

    #[test]
    fn only_a_saved_total_is_known_before_the_next_run() {
        let end = with_total(Some(4));
        assert_eq!(end.price_before_next(), PriceBefore::Known(4));

        let lost = AgentEnd {
            is_total_saved: false,
            ..end.clone()
        };
        assert_eq!(lost.price_before_next(), PriceBefore::Unknown);
        let unknown = with_total(None).price_before_next();
        assert_eq!(unknown, PriceBefore::Unknown);
        // We stopped it, whatever it wrote before.
        for stopped in [
            StepEnd::Stopped,
            StepEnd::Stalled,
            StepEnd::Limit(LimitKind::Time),
        ] {
            let end = AgentEnd {
                end: stopped,
                ..end.clone()
            };
            assert_eq!(end.price_before_next(), PriceBefore::Unknown);
        }
    }

    #[test]
    fn debug_has_no_foreign_text() {
        let foreign = || "from a repo".to_string();
        let ends = [
            StepEnd::Done(Yield::Plan(foreign())),
            StepEnd::Failed {
                why: foreign(),
                again: true,
            },
            StepEnd::GaveUp(foreign()),
            StepEnd::Login(foreign()),
            StepEnd::Limit(LimitKind::Time),
            StepEnd::UsageLimit { until: None },
            StepEnd::Stalled,
            StepEnd::Stopped,
        ];
        for end in ends {
            let end = AgentEnd {
                end,
                answer: Some(foreign().into()),
                words: foreign(),
                refused: vec![foreign()],
                spent: Spent::default(),
                price_of: PriceOf::Conversation,
                conversation_micro_dollars: None,
                is_total_saved: false,
                is_conversation_lost: false,
                left_out: Vec::new(),
                blocked: Vec::new(),
                about_login: None,
                is_memory_open: false,
            };
            let text = format!("{end:?}");
            assert!(!text.contains("repo"), "{text}");
        }
    }
}
