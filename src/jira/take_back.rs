//! Deletes a story that cruisectl has just created, as long as nobody did
//! anything with it since.

use jiff::{SignedDuration, Timestamp};
use reqwest::Method;
use serde_json::Value;
use uuid::Uuid;

use super::client::NotRead;
use super::create::MARK;
use super::details::path;
use super::wire::{number, text};
use super::writer::Writer;
use crate::domain::StoryKey;
use crate::ports::PortError;

const PERMISSIONS: &str = "/rest/api/3/mypermissions";
const DELETE: &str = "DELETE_ISSUES";
/// What nobody but a person adds to a story.
const FIELDS: &str = "created,comment,worklog,attachment,subtasks,issuelinks";
/// Jira itself can note a change while it creates a story, such as the epic.
const CREATING: SignedDuration = SignedDuration::from_secs(5);

impl Writer<'_> {
    /// Without `is_sure`, it only checks whether the story could be deleted.
    pub async fn take_back(
        &self,
        key: &StoryKey,
        mark: Uuid,
        is_sure: bool,
    ) -> Result<(), PortError> {
        let path = path(key)?;
        let check = async {
            self.may_delete(key).await?;
            self.is_untouched(key, &path, mark).await
        };
        self.limit.prepare(check).await?;
        if !is_sure {
            return Ok(());
        }
        let turn = self.client.turn(self.limit).await?;
        let request = (Method::DELETE, path.as_str(), [].as_slice());
        let sent = self.client.change(turn, request, &Value::Null, self.limit);
        sent.await.map(drop).map_err(|failure| failure.error)
    }

    async fn may_delete(&self, key: &StoryKey) -> Result<(), PortError> {
        let query = [("issueKey", key.0.as_str()), ("permissions", DELETE)];
        let found = self.client.read::<Value>(PERMISSIONS, &query).await;
        let found = found.map_err(|failure| gone(key, failure))?;
        if found["permissions"][DELETE]["havePermission"] == true {
            return Ok(());
        }
        refused(format!(
            "Your account may not delete stories in this project, so {key} stays. You can change \
             it in your browser."
        ))
    }

    /// Whatever isn't clear counts as touched.
    async fn is_untouched(&self, key: &StoryKey, path: &str, mark: Uuid) -> Result<(), PortError> {
        let query = [
            ("fields", FIELDS),
            ("properties", MARK),
            ("expand", "changelog"),
        ];
        let story = self.client.read::<Value>(path, &query).await;
        let story = story.map_err(|failure| gone(key, failure))?;
        let ours = story["properties"][MARK]["id"].as_str();
        let is_ours = ours == Some(mark.to_string().as_str());
        if !is_ours || text(&story["key"]).as_deref() != Some(key.0.as_str()) {
            return refused(format!(
                "{key} isn't the story any more that cruisectl created, so it stays."
            ));
        }
        if Self::has_additions(&story["fields"]) || self.was_changed(&story) {
            return refused(format!(
                "Somebody has changed {key} since it was created, so it stays. You can delete it \
                 in your browser."
            ));
        }
        Ok(())
    }

    fn has_additions(fields: &Value) -> bool {
        let is_filled = |value: &Value| match value {
            Value::Array(list) => !list.is_empty(),
            // Lists with pages. What Jira leaves out may have something in it.
            other => number(&other["total"]) != Some(0),
        };
        let names = FIELDS.split(',').filter(|name| *name != "created");
        !fields.is_object() || names.into_iter().any(|name| is_filled(&fields[name]))
    }

    fn was_changed(&self, story: &Value) -> bool {
        let time = |value: &Value| value.as_str()?.parse::<Timestamp>().ok();
        let Some(created) = time(&story["fields"]["created"]) else {
            return true;
        };
        let log = &story["changelog"];
        let Some(entries) = log["histories"].as_array() else {
            return true;
        };
        let is_from_creating = |entry: &Value| {
            let age = time(&entry["created"]).map(|at| at.duration_since(created));
            let is_mine = entry["author"]["accountId"] == self.me;
            is_mine && age.is_some_and(|age| (SignedDuration::ZERO..=CREATING).contains(&age))
        };
        let is_all = number(&log["total"]) == Some(entries.len() as u64);
        !is_all || !entries.iter().all(is_from_creating)
    }
}

fn refused(why: String) -> Result<(), PortError> {
    Err(PortError::Refused(why))
}

fn gone(key: &StoryKey, failure: NotRead) -> PortError {
    match (failure.status, failure.error) {
        (Some(404), PortError::Refused(_)) => {
            PortError::Refused(format!("{key} isn't in Jira any more."))
        }
        (_, error) => error,
    }
}
