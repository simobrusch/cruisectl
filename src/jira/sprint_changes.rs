//! Creates, starts and ends sprints.
//!
//! A sprint is only changed right after a look at it. The address for changes
//! takes parts of a sprint, so that nothing else is overwritten.

use jiff::Timestamp;
use reqwest::Method;
use serde_json::{Value, json};

use super::client::Client;
use super::client::NotRead;
use super::cursor::values;
use super::wire::{number, text, unexpected};
use super::writer::{Rounds, Writer};
use crate::domain::{IssueId, SprintFacts, SprintState};
use crate::ports::{NewSprint, PortError, SprintStart};

const SPRINT: &str = "/rest/agile/1.0/sprint";
/// Without a board, so that it takes the stories of all of them.
const BACKLOG: &str = "/rest/agile/1.0/backlog/issue";

impl Writer<'_> {
    pub async fn sprints(&self) -> Result<Vec<SprintFacts>, PortError> {
        let path = format!("/rest/agile/1.0/board/{}/sprint", self.board);
        let found = values(self.client, &path, &[("state", "active,future")]).await?;
        found.iter().map(facts).collect()
    }

    pub async fn sprint(&self, id: u64) -> Result<SprintFacts, PortError> {
        read(self.client, id).await
    }

    pub async fn create_sprint(&self, sprint: &NewSprint) -> Result<(), PortError> {
        let mut body = json!({"name": sprint.name, "originBoardId": self.board});
        if !sprint.goal.is_empty() {
            body["goal"] = json!(sprint.goal);
        }
        let turn = self.client.turn(self.limit).await?;
        let change = (Method::POST, SPRINT, &[][..]);
        let sent = self.client.change(turn, change, &body, self.limit).await;
        sent.map(drop).map_err(|failure| failure.error)
    }

    pub async fn start_sprint(&self, start: &SprintStart) -> Result<(), PortError> {
        let mut body = json!({
            "state": "active",
            "startDate": in_jiras_form(start.starts),
            "endDate": in_jiras_form(start.ends),
        });
        if start.goal != start.expected.goal {
            body["goal"] = json!(start.goal);
        }
        let is_same = |now: &SprintFacts| *now == start.expected;
        self.change_sprint(&start.expected, is_same, &body).await
    }

    pub async fn close_sprint(&self, sprint: &SprintFacts) -> Result<(), PortError> {
        // Another goal or date makes no difference for what gets lost.
        let is_same = |now: &SprintFacts| now.state == sprint.state && now.name == sprint.name;
        self.change_sprint(sprint, is_same, &json!({"state": "closed"}))
            .await
    }

    async fn change_sprint(
        &self,
        sprint: &SprintFacts,
        is_same: impl Fn(&SprintFacts) -> bool,
        body: &Value,
    ) -> Result<(), PortError> {
        let path = format!("{SPRINT}/{}", sprint.id);
        let mut rounds = Rounds::default();
        loop {
            let now = self.limit.prepare(self.sprint(sprint.id)).await?;
            let seen = Some(self.now());
            if !is_same(&now) {
                // Without the other sprints, the name alone has to do.
                let outline = self.outline().await.ok();
                let name = outline.map(|x| x.sprint_name(sprint.id, &sprint.name));
                let name = name.unwrap_or_else(|| sprint.name.clone());
                return Err(PortError::Refused(format!(
                    "Somebody changed {name} in the meantime. Look at it again."
                )));
            }
            let sent = self.send(&[], seen, (Method::POST, &path), body).await;
            match sent.map_err(|failure| failure.error)? {
                Some(_) => return Ok(()),
                None => rounds.again()?,
            }
        }
    }

    pub async fn drop_from_sprint(
        &self,
        sprint: u64,
        stories: &[IssueId],
    ) -> Result<Vec<IssueId>, PortError> {
        let mut rounds = Rounds::default();
        loop {
            let looking = self.still_in_sprint(sprint, stories);
            let here = self.limit.prepare(looking).await?;
            let seen = Some(self.now());
            let (here, mut refused): (Vec<_>, Vec<_>) =
                stories.iter().cloned().partition(|id| here.contains(id));
            if here.is_empty() {
                return Ok(refused);
            }
            let body = json!({ "issues": here });
            let sent = self.send(&here, seen, (Method::POST, BACKLOG), &body).await;
            match sent.map_err(|failure| failure.error)? {
                Some(answer) => {
                    let left_out = self.left_out(&answer, &here)?.into_iter();
                    refused.extend(left_out.map(|(id, _)| id));
                    return Ok(refused);
                }
                None => rounds.again()?,
            }
        }
    }
}

async fn read(client: &Client, id: u64) -> Result<SprintFacts, PortError> {
    let found: Result<Value, NotRead> = client.read(&format!("{SPRINT}/{id}"), &[]).await;
    match found {
        Ok(found) => facts(&found),
        Err(failure) if failure.status == Some(404) => {
            let text = "Jira doesn't have this sprint any more, or your account can't see it.";
            Err(PortError::Refused(text.into()))
        }
        Err(failure) => Err(failure.error),
    }
}

/// A sprint can't be changed unless all of this is known.
fn facts(sprint: &Value) -> Result<SprintFacts, PortError> {
    let id = number(&sprint["id"]).ok_or_else(unexpected)?;
    let state = match sprint["state"].as_str() {
        Some("future") => SprintState::Future,
        Some("active") => SprintState::Active,
        Some("closed") => SprintState::Closed,
        _ => return Err(unexpected()),
    };
    let time = |name: &str| sprint[name].as_str().and_then(|x| x.parse().ok());
    Ok(SprintFacts {
        id,
        // As the board calls it.
        name: text(&sprint["name"]).unwrap_or_else(|| format!("Sprint {id}")),
        goal: text(&sprint["goal"]).unwrap_or_default(),
        state,
        starts: time("startDate"),
        ends: time("endDate"),
    })
}

fn in_jiras_form(at: Timestamp) -> String {
    at.strftime("%Y-%m-%dT%H:%M:%S.000Z").to_string()
}
