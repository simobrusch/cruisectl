//! What the user sees of a work, and what they can want of it.

use std::fmt;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{Hold, LeftOver, Need, Open, Phase, Spent, Step, Waiting, WeakId, WorkId};
use crate::domain::{JiraAccount, PrId, Reviewer, StoryKey};

/// A work as the engine shows it. Its texts come from stories, agents and GitHub.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkView {
    pub id: WorkId,
    /// Whose story it is. Another site can have a story with the same key.
    pub account: Option<JiraAccount>,
    /// The ID of the login on GitHub that it acts for. `None` if that is lost.
    pub me: Option<String>,
    pub story: StoryKey,
    /// Such as `shop/pay`.
    pub repo: String,
    pub branch: String,
    /// The program that the user chose, as it is called in a terminal.
    pub agent: Option<String>,
    pub phase: Phase,
    /// The step that runs or is being looked up.
    pub step: Option<Step>,
    pub hold: Option<Hold>,
    pub wait: Option<Waiting>,
    /// Since when the phase or the hold is as it is.
    pub since: Timestamp,
    pub round: u8,
    pub pr: Option<PrId>,
    pub spent: Spent,
    /// Its place among those that wait to begin. The first one has 0.
    pub place: Option<usize>,
    /// Why it does nothing although it could.
    pub trouble: Option<String>,
    pub last_run: Option<RunNotes>,
    /// What GitHub doesn't have of it. It is left behind if the work ends now.
    pub left: Option<LeftOver>,
}

/// Its texts must not get into a log.
impl fmt::Debug for WorkView {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WorkView")
            .field("id", &self.id)
            .field("phase", &self.phase)
            .finish_non_exhaustive()
    }
}

impl WorkView {
    /// Whether it goes on by itself, now or once something else has come to its end.
    pub fn is_under_way(&self) -> bool {
        self.goes_on_later() && self.trouble.is_none()
    }

    /// The same after the next start of the engine, which tries again what failed.
    pub fn goes_on_later(&self) -> bool {
        matches!(self.phase, Phase::Doing(_) | Phase::Checking) && self.hold.is_none()
    }

    /// Whether nothing happens until the user acts.
    pub fn needs_user(&self) -> bool {
        let is_stuck = self.hold.is_some() || self.trouble.is_some();
        (is_stuck || self.phase == Phase::Clean) && !self.phase.is_over()
    }

    /// Whether the user can let it go on. Weakened checks and what the agents can't settle
    /// need more than that, and what the user has taken over has to be handed back.
    pub fn can_go_on(&self) -> bool {
        let needs_more = |hold: &Hold| {
            use Hold::{Needs, TakenOver, Weakened};
            matches!(hold, TakenOver | Weakened(_) | Needs(Need::Disputed(_)))
        };
        let is_question = |hold: &Hold| !needs_more(hold);
        !self.phase.is_over() && self.hold.as_ref().is_some_and(is_question)
    }

    /// Whether it asks about its story, which can be checked once more.
    pub fn can_check_again(&self) -> bool {
        let is_about_story =
            |hold: &Hold| matches!(hold, Hold::Needs(Need::NotReady(_) | Need::NotChecked(_)));
        !self.phase.is_over() && self.hold.as_ref().is_some_and(is_about_story)
    }

    /// Whether it asks about something that another login on GitHub can help with.
    pub fn takes_other_login(&self) -> bool {
        !self.phase.is_over() && self.hold.as_ref().is_some_and(Hold::takes_other_login)
    }

    /// Whether it takes an order from the user. While an agent is at work, it doesn't.
    pub fn can_be_told(&self) -> bool {
        let rests = matches!(self.phase, Phase::Checking | Phase::Clean | Phase::WithTeam);
        let may = self.hold.is_some() || rests;
        may && !self.phase.is_over() && self.hold != Some(Hold::TakenOver)
    }

    /// Whether it begins by itself as soon as there is a place for it.
    pub fn waits_to_begin(&self) -> bool {
        self.phase == Phase::Queued && self.hold.is_none()
    }
}

/// What to show about the last run of an agent. All of it is safe to show.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunNotes {
    pub step: Uuid,
    #[serde(default)]
    pub words: String,
    /// What it wanted to do and wasn't allowed to.
    #[serde(default)]
    pub refused: Vec<String>,
    /// What it couldn't reach.
    #[serde(default)]
    pub blocked: Vec<String>,
    /// The names of the user's proxies that it didn't use.
    #[serde(default)]
    pub left_out: Vec<String>,
    #[serde(default)]
    pub about_login: Option<String>,
    /// Nothing limited its memory.
    #[serde(default)]
    pub is_memory_open: bool,
}

/// Without the texts of the agent.
impl fmt::Debug for RunNotes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RunNotes")
            .field("step", &self.step)
            .finish_non_exhaustive()
    }
}

/// Something about works that the user asks the engine for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WorkRequest {
    /// Hands a story over to an agent.
    Start(HandOver),
    /// Changes the place of a work among those that wait to begin.
    Move { work: WorkId, place: usize },
    Tell {
        work: WorkId,
        /// [`WorkView::since`] as the user saw it. An answer must not count for a question
        /// that came later.
        seen: Timestamp,
        what: UserWish,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HandOver {
    pub story: StoryKey,
    /// Whose story the user saw. If another account counts by now, nothing begins.
    pub account: Option<JiraAccount>,
    /// The ID of the GitHub login that they saw. The work acts for nobody else.
    pub me: Option<String>,
    /// Such as `shop/pay`.
    pub repo: String,
    /// The program, or `None` for the one from the settings.
    pub agent: Option<String>,
    /// As the user saw them. If one of them isn't so any more, nothing begins.
    pub model: Option<String>,
    pub branch: String,
    pub reviewer: Reviewer,
}

/// What the user wants from a work. The engine adds what only it can know.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum UserWish {
    Pause,
    Go,
    /// Look again whether the story is ready.
    CheckAgain,
    /// The same, but on GitHub it acts for the login with this ID from now on.
    GoAs(String),
    TakeOver,
    /// The engine looks which files the folder has now.
    HandBack,
    /// These weakened checks are fine, for this reason.
    Accept {
        checks: Vec<WeakId>,
        reason: String,
    },
    /// About something that the agent has rejected, or that our reviewer has found.
    Decide {
        point: Open,
        /// Why it stays as it is, or `None` to have it fixed.
        leave: Option<String>,
    },
    Undo,
    SendBack(String),
    Drop,
}

impl UserWish {
    /// Whether it says what to do about something that the user has read.
    pub fn is_answer(&self) -> bool {
        match self {
            Self::Go
            | Self::CheckAgain
            | Self::GoAs(_)
            | Self::Accept { .. }
            | Self::Decide { .. }
            | Self::Undo
            | Self::SendBack(_) => true,
            Self::Pause | Self::TakeOver | Self::HandBack | Self::Drop => false,
        }
    }
}
