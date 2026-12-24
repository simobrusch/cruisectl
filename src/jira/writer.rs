//! What all changes of stories share.

use std::time::Duration;

use reqwest::Method;
use serde_json::Value;

use super::board::{Board, sprints};
use super::client::{Answer, Client, NotDone};
use super::limit::Limit;
use super::memory::Memory;
use super::outline::Outline;
use super::own::Own;
use super::wire::{issue_id, number};
use crate::clock::{Clock, Moment};
use crate::domain::IssueId;
use crate::ports::PortError;

/// How long a comparison with what others did counts.
const FRESH: Duration = Duration::from_secs(1);

/// How often the stories are read again if they got too old.
const MOST_ROUNDS: usize = 3;

/// Counts how often the stories were read for the same request.
#[derive(Default)]
pub(super) struct Rounds(usize);

impl Rounds {
    /// Call this when the stories got too old before the request.
    pub fn again(&mut self) -> Result<(), PortError> {
        self.0 += 1;
        if self.0 <= MOST_ROUNDS {
            return Ok(());
        }
        let text = "Jira answers too slowly to do this safely.";
        Err(PortError::NotSent(text.into()))
    }
}

/// Makes one change.
pub(crate) struct Writer<'a> {
    pub(super) client: &'a Client,
    /// The ID of the user.
    pub(super) me: &'a str,
    pub(super) board: u64,
    pub(super) clock: &'a Clock,
    /// For all requests of the change.
    pub(super) limit: Limit,
    pub(super) memory: &'a Memory,
    pub(super) own: &'a Own,
}

impl Writer<'_> {
    pub(super) fn now(&self) -> Moment {
        Moment::now(self.clock)
    }

    /// Asks Jira only if no fetch has read the board yet.
    pub(super) async fn outline(&self) -> Result<Outline, PortError> {
        if let Some(outline) = self.memory.outline() {
            return Ok(outline);
        }
        let mut board = Board::read(self.client, self.board, None).await?;
        let sprints = if board.parts.sprints {
            match sprints(self.client, self.board).await {
                // The guess was wrong.
                Err(failure) if failure.status == Some(400) && board.is_guess => {
                    board.parts.sprints = false;
                    Vec::new()
                }
                sprints => sprints?,
            }
        } else {
            Vec::new()
        };
        let outline = Outline::of_board(&board, sprints);
        self.memory.keep_outline(outline.clone());
        Ok(outline)
    }

    /// Whether what we knew about a story at that time still counts.
    pub(super) fn is_fresh(&self, seen: Option<Moment>) -> bool {
        seen.is_some_and(|seen| self.now().since(seen) <= FRESH)
    }

    /// Sends a change of these stories. `None` if Jira didn't get it, because
    /// its turn came too long after we have `seen` where they are: someone else
    /// may have moved them meanwhile, so they have to be compared again.
    pub(super) async fn send(
        &self,
        ids: &[IssueId],
        seen: Option<Moment>,
        (method, path): (Method, &str),
        body: &Value,
    ) -> Result<Option<Answer>, NotDone> {
        let turn = self.client.turn(self.limit).await?;
        if !self.is_fresh(seen) {
            return Ok(None);
        }
        self.own.note(ids, self.now());
        let sent = self
            .client
            .change(turn, (method, path, &[]), body, self.limit);
        sent.await.map(Some)
    }

    /// The stories that Jira left out of a change, and why. A 207 looks like a
    /// success, but tells about each story.
    pub(super) fn left_out(
        &self,
        answer: &Answer,
        ids: &[IssueId],
    ) -> Result<Vec<(IssueId, String)>, PortError> {
        if answer.status != 207 {
            return Ok(Vec::new());
        }
        let entries = answer.body.as_ref().and_then(|x| x["entries"].as_array());
        let entries: Vec<&Value> = entries.into_iter().flatten().collect();
        let mut left_out = Vec::new();
        for id in ids {
            let is_it = |x: &&&Value| issue_id_of(x).as_ref() == Some(id);
            let entry = entries.iter().find(is_it);
            let status = entry.and_then(|entry| number(&entry["status"]));
            let (Some(entry), Some(status)) = (entry, status) else {
                let text = "Jira's answer doesn't tell what became of every story.";
                return Err(PortError::Other(text.into()));
            };
            if !(200..300).contains(&status) {
                left_out.push((id.clone(), self.why(entry, status)));
            }
        }
        Ok(left_out)
    }

    fn why(&self, entry: &Value, status: u64) -> String {
        let errors = entry["errors"].as_array().into_iter().flatten();
        let errors: Vec<&str> = errors.filter_map(Value::as_str).collect();
        let text = self.client.presentable(&errors.join(" "));
        if text.is_empty() {
            return format!("Jira refused this (error {status}).");
        }
        text
    }
}

fn issue_id_of(entry: &Value) -> Option<IssueId> {
    issue_id(&serde_json::json!({ "id": entry["issueId"] }))
}
