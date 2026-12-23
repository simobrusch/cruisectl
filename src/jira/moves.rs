//! Moves a story to another status, along the ways of Jira's workflow.

mod fields;

use std::slice;

use reqwest::Method;
use serde_json::{Map, Value, json};

pub(super) use self::fields::options;
use self::fields::{Field, fields, fill, is_field_id};
use super::client::NotDone;
use super::wire::{list, text};
use super::writer::{Rounds, Writer};
use crate::domain::{Choice, Status, StatusId};
use crate::ports::{PortError, StatusMove};

/// A transition that leads to one of the wanted statuses.
struct Way {
    id: String,
    name: String,
    to: Status,
    fields: Vec<Field>,
}

enum Plan {
    /// The story has a wanted status already.
    Stay(Status),
    Go {
        way: Way,
        fields: Map<String, Value>,
    },
}

impl Writer<'_> {
    pub async fn move_story(&self, change: &StatusMove) -> Result<Status, PortError> {
        let path = format!("/rest/api/3/issue/{}/transitions", change.id);
        let mut rounds = Rounds::default();
        let way = loop {
            let (way, fields) = match self.limit.prepare(self.plan_move(change)).await? {
                Plan::Stay(status) => return Ok(status),
                Plan::Go { way, fields } => (way, fields),
            };
            let mut body = json!({ "transition": { "id": way.id } });
            if !fields.is_empty() {
                body["fields"] = fields.into();
            }
            let (ids, address) = (slice::from_ref(&change.id), (Method::POST, path.as_str()));
            match self.send(ids, Some(self.now()), address, &body).await {
                Ok(Some(_)) => break way,
                Ok(None) => rounds.again()?,
                Err(failure) => return Err(self.explained(change, failure).await),
            }
        };
        // Something else in Jira may have moved it on.
        let now = self.limit.check(self.read_story(change, &[])).await;
        Ok(match now {
            Some(Ok((status, _))) => status,
            // The change is made, whatever became of this look at it.
            _ => way.to,
        })
    }

    /// The ways depend on the status, so that is read after them, right before
    /// the change.
    async fn plan_move(&self, change: &StatusMove) -> Result<Plan, PortError> {
        let path = format!("/rest/api/3/issue/{}/transitions", change.id);
        let query = [("expand", "transitions.fields")];
        let mut found: Value = self.client.get(&path, &query).await?;
        let all = list(&mut found, "/transitions")?;
        let ways: Vec<Way> = all
            .iter()
            .filter_map(|way| self::way(way, change))
            .collect();
        let (now, story) = self.read_story(change, &ways).await?;
        if now.id != change.expected {
            return Err(PortError::Changed { now: now.name });
        }
        if change.to.contains(&now.id) {
            return Ok(Plan::Stay(now));
        }
        if ways.is_empty() {
            let target = self.outline().await?.target_name(&change.to);
            return Err(no_way(&now, &target, all.is_empty()));
        }
        let way = choose(ways, change, &now)?;
        let fields = fill(&way.fields, &change.fields, &story["fields"])?;
        Ok(Plan::Go { way, fields })
    }

    /// The status of the story, and what it has in the fields that the ways need.
    async fn read_story(
        &self,
        change: &StatusMove,
        ways: &[Way],
    ) -> Result<(Status, Value), PortError> {
        let needed = ways.iter().flat_map(|way| &way.fields);
        let needed = needed.filter(|x| x.is_required && is_field_id(&x.id));
        let mut asked = vec!["status"];
        for field in needed {
            if !asked.contains(&field.id.as_str()) {
                asked.push(&field.id);
            }
        }
        let path = format!("/rest/api/3/issue/{}", change.id);
        let query = [("fields", asked.join(","))];
        let query = query
            .each_ref()
            .map(|(name, value)| (*name, value.as_str()));
        let story: Value = self.client.get(&path, &query).await?;
        let status = status(&story["fields"]["status"]).ok_or_else(|| {
            let text = "Jira didn't tell the status of the story.";
            PortError::Other(text.into())
        })?;
        Ok((status, story))
    }

    /// Why Jira didn't move the story. If someone else moved it at the same
    /// moment, the way that we chose is gone as well.
    async fn explained(&self, change: &StatusMove, failure: NotDone) -> PortError {
        let is_conflict = failure.status == Some(409);
        if !is_conflict && failure.status != Some(400) {
            return failure.error;
        }
        match self.limit.check(self.read_story(change, &[])).await {
            Some(Ok((now, _))) if now.id != change.expected => PortError::Changed { now: now.name },
            _ if is_conflict => PortError::Refused(format!(
                "Someone else changed {} at the same moment, so it wasn't moved. Try again.",
                change.key
            )),
            _ => failure.error,
        }
    }
}

fn status(status: &Value) -> Option<Status> {
    let id = text(&status["id"])?;
    let name = text(&status["name"]).unwrap_or_else(|| "Unknown".into());
    Some(Status {
        id: StatusId(id),
        name,
    })
}

/// A looped way leads back to where the story is.
fn way(way: &Value, change: &StatusMove) -> Option<Way> {
    let to = status(&way["to"]).filter(|to| change.to.contains(&to.id))?;
    let is_usable = way["looped"] != true && way["isAvailable"] != false;
    let id = text(&way["id"]).filter(|_| is_usable)?;
    Some(Way {
        name: text(&way["name"]).unwrap_or_else(|| format!("Way {id}")),
        id,
        to,
        fields: fields(&way["fields"]),
    })
}

fn no_way(from: &Status, to: &str, has_none: bool) -> PortError {
    let from = &from.name;
    PortError::Refused(if has_none {
        format!(
            "Jira offers you no way out of {from}. You may lack the permission to move stories."
        )
    } else {
        format!("Jira's workflow has no way from {from} to {to}.")
    })
}

/// What the user gets to pick. The same way can start from several statuses, so
/// it says for which one it was offered.
fn offer(way: &Way, from: &Status) -> String {
    format!("{}@{}", way.id, from.id.0)
}

fn choose(ways: Vec<Way>, change: &StatusMove, from: &Status) -> Result<Way, PortError> {
    if let Some(via) = &change.via {
        let mut ways = ways.into_iter();
        return ways.find(|way| offer(way, from) == *via).ok_or_else(|| {
            let key = &change.key;
            let text = format!("The way that you chose for {key} is gone. Move it again.");
            PortError::Refused(text)
        });
    }
    let (first, others) = match <[Way; 1]>::try_from(ways) {
        Ok([only]) => return Ok(only),
        Err(ways) => (ways[0].to.id.clone(), ways),
    };
    let is_same_end = others.iter().all(|way| way.to.id == first);
    let label = |way: &Way| {
        if is_same_end {
            return way.name.clone();
        }
        format!("{} (to {})", way.name, way.to.name)
    };
    let choices = others.iter().map(|way| Choice {
        via: offer(way, from),
        label: label(way),
    });
    Err(PortError::Choose(choices.collect()))
}
