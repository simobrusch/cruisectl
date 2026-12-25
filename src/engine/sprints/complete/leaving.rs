//! Takes everything open out of a sprint, and looks at what is left.

use std::collections::{BTreeSet, HashSet};
use std::time::Duration;

use tokio::time::sleep;
use uuid::Uuid;

use super::super::wording::maybe_left;
use super::super::{Account, Engine, is_unknown};
use crate::domain::{Action, IssueId, SprintItem, SprintReport, StoryKey};
use crate::engine::text::{one_line, refused};
use crate::ports::{PortError, Refusal};
use crate::protocol::ActionOutcome;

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
    /// Moves the stories of this board like the user would, but without a way back:
    /// a closed sprint takes nothing.
    pub(super) async fn move_open(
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

    /// The stories of this board that are where they should go. The board is read
    /// again after a failure, so it tells also what became of a lost answer.
    pub(super) fn moved(&self, before: &SprintReport, to: Option<u64>) -> Vec<StoryKey> {
        let state = self.lock();
        let has_moved = |key: &StoryKey| {
            let mut stories = state.board.stories.iter();
            stories.any(|story| story.key == *key && story.sprint == to)
        };
        let keys = before.open.iter().map(|story| &story.key);
        keys.filter(|key| has_moved(key)).cloned().collect()
    }

    /// The other boards have places of their own, so their stories go to their
    /// backlogs, as they do in Jira. Those that did are in `dropped`, also after
    /// an error.
    pub(super) async fn let_go(
        &self,
        account: &Account,
        now: &SprintReport,
        dropped: &mut Vec<StoryKey>,
    ) -> Result<(), PortError> {
        let id = now.sprint.id;
        for stories in now.elsewhere.chunks(AT_ONCE) {
            let ids: Vec<IssueId> = stories.iter().map(|story| story.id.clone()).collect();
            let call = self.ask_jira(account, async move |jira| {
                jira.drop_from_sprint(id, &ids).await
            });
            let (left, error) = match call.await {
                Ok(left) => (left, None),
                Err(error) if is_unknown(&error) => {
                    // The sprint itself tells what became of them.
                    let look = self.report(account, id).await;
                    let left = look.map_err(|_| maybe(&error, stories))?;
                    let left = left.left().map(|item| item.id.clone()).collect();
                    (left, Some(error))
                }
                Err(error) => return Err(error),
            };
            let (stuck, gone): (Vec<SprintItem>, Vec<SprintItem>) = stories
                .iter()
                .cloned()
                .partition(|story| left.contains(&story.id));
            dropped.extend(gone.into_iter().map(|story| story.key));
            if stuck.is_empty() {
                continue;
            }
            if let Some(error) = error {
                return Err(maybe(&error, &stuck));
            }
            let refusals = stuck.into_iter().map(|story| Refusal {
                key: story.key,
                why: "Jira didn't take it out of the sprint.".into(),
            });
            let refusals: Vec<Refusal> = refusals.collect();
            return Err(PortError::NotSent(refused(&refusals)));
        }
        Ok(())
    }

    /// What is in the sprint now. As long as that is only what has just left it,
    /// Jira may not have noticed yet.
    pub(super) async fn look_after_moving(
        &self,
        account: &Account,
        before: &SprintReport,
    ) -> Result<SprintReport, PortError> {
        let moved = before.left().chain(&before.sub_tasks);
        let moved: HashSet<&IssueId> = moved.map(|item| &item.id).collect();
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
        let look = self.look_into(account, id).await;
        look.map(|(report, _)| report)
    }

    /// Also tells all projects that have something in the sprint.
    pub(super) async fn look_into(
        &self,
        account: &Account,
        id: u64,
    ) -> Result<(SprintReport, Vec<String>), PortError> {
        let contents = self.ask_jira(account, async move |jira| jira.sprint_contents(id).await);
        let contents = contents.await?;
        let projects = contents.items.iter().filter_map(|item| item.key.project());
        let projects: BTreeSet<String> = projects.map(Into::into).collect();
        Ok((SprintReport::new(contents), projects.into_iter().collect()))
    }
}

/// After a lost answer: Jira may still take these out of the sprint.
fn maybe(error: &PortError, stories: &[SprintItem]) -> PortError {
    PortError::NotSent(maybe_left(&one_line(&error.to_string()), stories))
}
