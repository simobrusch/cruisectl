//! Completes a sprint once nothing open is left in it.

mod leaving;

use super::wording::{already_gone, blocked, completed, may_not, stays_open, still_open, unclear};
use super::{Account, BUSY, Engine, is_unknown};
use crate::domain::sprint_name::called;
use crate::domain::{
    Right, SprintAnswer, SprintReport, SprintState, StoryKey, is_same_name, list_name,
};
use crate::engine::text::one_line;
use crate::ports::PortError;

const CHANGED: &str = "The sprint changed in the meantime. Nothing was done. Look at it again.";
const OTHER_NAME: &str = "That isn't the name of the sprint, so nothing was changed.";
const NO_TARGET: &str = "The sprint for the open stories isn't on the board any more, so nothing \
    was changed. Pick another place.";
const NOT_ACTIVE: &str = "This sprint isn't active, so it can't be completed.";

impl Engine {
    pub(super) async fn before_end(
        &self,
        account: &Account,
        sprint: u64,
    ) -> Result<SprintAnswer, String> {
        let look = self.look_into(account, sprint).await;
        let (report, projects) = look.map_err(|error| error.to_string())?;
        if report.sprint.state != SprintState::Active {
            return Err(NOT_ACTIVE.into());
        }
        self.may_complete(account, &report, projects).await?;
        Ok(SprintAnswer::End { report, note: None })
    }

    pub(super) async fn complete_sprint(
        &self,
        account: &Account,
        seen: SprintReport,
        to: Option<u64>,
        typed: &str,
    ) -> Result<SprintAnswer, String> {
        let _turn = self.sprint_turn().try_lock().map_err(|_| BUSY)?;
        self.may_change_sprints()?;
        let id = seen.sprint.id;
        if !is_same_name(typed, &seen.sprint.name) {
            return Err(OTHER_NAME.into());
        }
        let name = called(&self.lock().board.sprints, id, &seen.sprint.name);
        let look = self.look_into(account, id).await;
        let (now, projects) = look.map_err(|error| error.to_string())?;
        if now.sprint.state != SprintState::Active {
            return Err(NOT_ACTIVE.into());
        }
        if !now.is_same(&seen) {
            let note = Some(CHANGED.into());
            return Ok(SprintAnswer::End { report: now, note });
        }
        if !now.blocking.is_empty() {
            return Err(blocked(&name, &now.blocking));
        }
        let place = self.target(id, to)?;
        self.may_complete(account, &now, projects).await?;
        let logged = self.log_sprint("complete a sprint", &name).await?;
        let mut dropped = Vec::new();
        let result = self
            .empty_and_close(account, &now, &name, to, &mut dropped)
            .await;
        let error = result.as_ref().map_err(|failed| failed.error.clone());
        self.end_log(&logged, &error.copied());
        self.check_jira().await;
        match result {
            Ok(()) => {
                let text = completed(&name, &now.open, &place, &now.elsewhere);
                Ok(SprintAnswer::Done(text))
            }
            Err(NotClosed { text, .. }) => {
                let moved = self.moved(&now, to);
                Err(already_gone(&text, &moved, &place, &dropped))
            }
        }
    }

    /// Jira would only refuse the end once the stories have moved. It wants the
    /// right in every project of the sprint, also if everything of it is done.
    async fn may_complete(
        &self,
        account: &Account,
        report: &SprintReport,
        projects: Vec<String>,
    ) -> Result<(), String> {
        let call = self.ask_jira(account, async move |jira| jira.denied(&projects).await);
        let denied = call.await.map_err(|error| error.to_string())?;
        let moves = |project: &str| {
            let mut stories = report.open.iter().chain(&report.elsewhere);
            stories.any(|story| story.key.project() == Some(project))
        };
        let missing = denied.iter().find(|denied| match denied.right {
            Right::Sprints => true,
            Right::Plan => moves(&denied.project),
            Right::Move | Right::Rank => false,
        });
        missing.map_or(Ok(()), |x| Err(may_not(x.right, &x.project)))
    }

    /// How to call the place for the open stories, if it is there.
    fn target(&self, id: u64, to: Option<u64>) -> Result<String, String> {
        let state = self.lock();
        let is_there = |to: u64| to != id && state.board.sprints.iter().any(|x| x.id == to);
        if to.is_some_and(|to| !is_there(to)) {
            return Err(NO_TARGET.into());
        }
        Ok(list_name(to, &state.board.sprints, state.board.board))
    }

    async fn empty_and_close(
        &self,
        account: &Account,
        now: &SprintReport,
        name: &str,
        to: Option<u64>,
        dropped: &mut Vec<StoryKey>,
    ) -> Result<(), NotClosed> {
        let stays = |error: PortError| NotClosed {
            text: stays_open(name, &one_line(&error.to_string())),
            error,
        };
        self.move_open(account, now, to).await.map_err(stays)?;
        self.let_go(account, now, dropped).await.map_err(stays)?;
        let left = self.look_after_moving(account, now).await.map_err(stays)?;
        if !left.is_finished() {
            let text = still_open(name, &left.left().collect::<Vec<_>>());
            let error = PortError::NotSent(text.clone());
            return Err(NotClosed { text, error });
        }
        let sprint = left.sprint;
        let id = sprint.id;
        let call = self.ask_jira(account, async move |jira| jira.close_sprint(&sprint).await);
        let result = call.await;
        let result = self.settled(account, id, SprintState::Closed, result).await;
        result.map_err(|error| {
            if is_unknown(&error) {
                let text = unclear(name, "was completed", &error);
                return NotClosed { text, error };
            }
            stays(error)
        })
    }
}

/// Why the sprint wasn't completed, in full for the user and in short for the log.
struct NotClosed {
    text: String,
    error: PortError,
}
