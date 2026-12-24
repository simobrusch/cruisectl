//! Completes a sprint once nothing open is left in it.

use std::collections::HashSet;
use std::time::Duration;

use tokio::time::sleep;
use uuid::Uuid;

use super::wording::{blocked, completed, stays_open, still_open, unclear};
use super::{Account, BUSY, Engine, is_unknown};
use crate::domain::{
    Action, IssueId, SprintAnswer, SprintItem, SprintReport, SprintState, is_same_name, list_name,
};
use crate::engine::text::{one_line, refused};
use crate::ports::{PortError, Refusal};
use crate::protocol::ActionOutcome;

const CHANGED: &str = "The sprint changed in the meantime. Nothing was done. Look at it again.";
const OTHER_NAME: &str = "That isn't the name of the sprint, so nothing was changed.";
const NO_TARGET: &str = "The sprint for the open stories isn't on the board any more, so nothing \
    was changed. Pick another place.";
const NOT_ACTIVE: &str = "This sprint isn't active, so it can't be completed.";
/// Jira takes no more stories at once.
const AT_ONCE: usize = 50;
/// How long to wait before each look at what is left. Jira's search can lag.
const LOOKS: [Duration; 4] = [
    Duration::ZERO,
    Duration::from_secs(1),
    Duration::from_secs(2),
    Duration::from_secs(4),
];

impl Engine {
    pub(super) async fn before_end(
        &self,
        account: &Account,
        sprint: u64,
    ) -> Result<SprintAnswer, String> {
        let report = self.report(account, sprint).await;
        let report = report.map_err(|error| error.to_string())?;
        if report.sprint.state != SprintState::Active {
            return Err(NOT_ACTIVE.into());
        }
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
        let (id, name) = (seen.sprint.id, seen.sprint.name.clone());
        if !is_same_name(typed, &name) {
            return Err(OTHER_NAME.into());
        }
        let now = self.report(account, id).await;
        let now = now.map_err(|error| error.to_string())?;
        if now.sprint.state != SprintState::Active {
            return Err(NOT_ACTIVE.into());
        }
        if now != seen {
            let note = Some(CHANGED.into());
            return Ok(SprintAnswer::End { report: now, note });
        }
        if !now.blocking.is_empty() {
            return Err(blocked(&name, &now.blocking));
        }
        let place = self.target(id, to)?;
        let logged = self.log_sprint("complete a sprint", &name).await?;
        let result = self.empty_and_close(account, &now, to).await;
        let error = result.as_ref().map_err(|failed| failed.error.clone());
        self.end_log(&logged, &error.copied());
        self.check_jira().await;
        match result {
            Ok(()) => {
                let text = completed(&name, &now.open, &place, &now.elsewhere);
                Ok(SprintAnswer::Done(text))
            }
            Err(NotClosed { text, .. }) => Err(text),
        }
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
        to: Option<u64>,
    ) -> Result<(), NotClosed> {
        let name = &now.sprint.name;
        let stays = |error: PortError| NotClosed {
            text: stays_open(name, &one_line(&error.to_string())),
            error,
        };
        self.move_open(account, now, to).await.map_err(stays)?;
        self.let_go(account, now).await.map_err(stays)?;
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

    /// Moves the stories of this board like the user would, but without a way back:
    /// a closed sprint takes nothing.
    async fn move_open(
        &self,
        account: &Account,
        now: &SprintReport,
        to: Option<u64>,
    ) -> Result<(), PortError> {
        let is_known = |story: &SprintItem| {
            let state = self.lock();
            let mut stories = state.board.stories.iter();
            stories.any(|x| x.key == story.key && x.sprint == Some(now.sprint.id))
        };
        if !now.open.iter().all(is_known) {
            self.check_jira().await;
        }
        let client = Uuid::new_v4();
        let mut result = Ok(());
        for (request, stories) in (1..).zip(now.open.chunks(AT_ONCE)) {
            let action = Action::SetSprint {
                keys: stories.iter().map(|story| story.key.clone()).collect(),
                sprint: to,
            };
            let moving = self.act_for(account.as_ref(), client, request, action, true);
            match moving.await {
                ActionOutcome::Done(_) => {}
                ActionOutcome::Failed(why) | ActionOutcome::Busy(why) => {
                    result = Err(PortError::NotSent(why));
                    break;
                }
                // Jira never asks anything about a sprint.
                _ => {
                    let why = "Not every story could be moved.";
                    result = Err(PortError::NotSent(why.into()));
                    break;
                }
            }
        }
        self.forget_client(client);
        result
    }

    /// The other boards have places of their own, so their stories go to their
    /// backlogs, as they do in Jira.
    async fn let_go(&self, account: &Account, now: &SprintReport) -> Result<(), PortError> {
        let id = now.sprint.id;
        for stories in now.elsewhere.chunks(AT_ONCE) {
            let ids: Vec<IssueId> = stories.iter().map(|story| story.id.clone()).collect();
            let call = self.ask_jira(account, async move |jira| {
                jira.drop_from_sprint(id, &ids).await
            });
            let left = call.await?;
            let stuck = stories.iter().filter(|story| left.contains(&story.id));
            let stuck: Vec<Refusal> = stuck
                .map(|story| Refusal {
                    key: story.key.clone(),
                    why: "Jira didn't take it out of the sprint.".into(),
                })
                .collect();
            if !stuck.is_empty() {
                return Err(PortError::NotSent(refused(&stuck)));
            }
        }
        Ok(())
    }

    /// What is in the sprint now. As long as that is only what has just left it,
    /// Jira may not have noticed yet.
    async fn look_after_moving(
        &self,
        account: &Account,
        before: &SprintReport,
    ) -> Result<SprintReport, PortError> {
        let moved: HashSet<&IssueId> = before.left().map(|item| &item.id).collect();
        let mut last = Err(PortError::NotSent(String::new()));
        for pause in LOOKS {
            sleep(pause).await;
            last = self.report(account, before.sprint.id).await;
            let is_early = match &last {
                Ok(report) => {
                    let mut left = report.left();
                    !report.is_finished() && left.all(|item| moved.contains(&item.id))
                }
                Err(error) => matches!(error, PortError::NotYet(_)),
            };
            if !is_early {
                break;
            }
        }
        last
    }

    async fn report(&self, account: &Account, id: u64) -> Result<SprintReport, PortError> {
        let contents = self.ask_jira(account, async move |jira| jira.sprint_contents(id).await);
        contents.await.map(SprintReport::new)
    }
}

/// Why the sprint wasn't completed, in full for the user and in short for the log.
struct NotClosed {
    text: String,
    error: PortError,
}
