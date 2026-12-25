//! Creates stories, and finds one again whose answer got lost.

use jiff::Timestamp;
use reqwest::Method;
use serde_json::{Value, json};
use uuid::Uuid;

use super::client::{Client, Question};
use super::fields::{Fields, Kind, kinds};
use super::wire::{issue_id, list, number, text, unexpected};
use super::writer::Writer;
use crate::domain::{Choice, Created, IssueId, NewStory, StoryForm, StoryKey, cannot_fill_in};
use crate::ports::{CHANGE_LIMIT, PortError};

const CREATE: &str = "/rest/api/3/issue";
const PEOPLE: &str = "/rest/api/3/user/assignable/search";
/// The property of a story that has our mark.
pub(super) const MARK: &str = "cruisectl.draft";
/// What most teams call the usual work type.
const USUAL: &str = "Story";
/// Asks for this many entries at once. Jira may send fewer.
const PAGE: &str = "200";
/// More pages than anything here has. It only ends a loop that Jira causes.
const MOST_PAGES: usize = 50;
/// The clocks of Jira and of this computer differ a little.
const CLOCKS_DIFFER: i64 = 10;

impl Writer<'_> {
    /// What to fill in for a story of this work type.
    pub async fn form(
        &self,
        project: Option<&str>,
        kind: Option<&str>,
    ) -> Result<StoryForm, PortError> {
        let outline = self.outline().await?;
        let project = match project {
            Some(project) => project.to_string(),
            None => outline.project.clone().ok_or_else(no_project)?,
        };
        let kinds = self.kinds(&project).await?;
        let by_name = |name: &str| kinds.iter().find(|kind| kind.name == name);
        let kind = match kind {
            Some(name) => by_name(name).ok_or_else(|| gone(&project, name))?,
            None => by_name(USUAL).unwrap_or(&kinds[0]),
        };
        let fields = self.fields(&project, kind).await?;
        let people = if fields.wants_people() {
            people(self.client, &project).await?
        } else {
            Vec::new()
        };
        let (shown, cannot) = fields.to_fill_in(&people);
        Ok(StoryForm {
            project,
            kind: kind.name.clone(),
            fields: shown,
            cannot,
            text: fields.default_text(),
            has_estimate: outline.estimate.is_some(),
            kinds: kinds.into_iter().map(|kind| kind.name).collect(),
        })
    }

    /// Sends the story once, after a look at what Jira wants for it now.
    pub async fn create(&self, story: &NewStory) -> Result<Created, PortError> {
        let start = self.now();
        let prepared = self.limit.prepare(self.prepared(story)).await?;
        let (fields, left_out, has_estimate) = prepared;
        let mark = json!({"key": MARK, "value": {"id": story.mark}});
        let body = json!({"fields": fields, "properties": [mark]});
        let turn = self.client.turn(self.limit).await?;
        // The computer may have slept. By now, someone may have looked for the
        // story in vain and created it again.
        if self.now().since(start) > CHANGE_LIMIT {
            let text = "This took too long, so the story was not sent. Try again.";
            return Err(PortError::NotSent(text.into()));
        }
        let sent = self
            .client
            .change(turn, (Method::POST, CREATE, &[]), &body, self.limit);
        let answer = sent.await.map_err(|failure| failure.error)?;
        let created = answer.body.as_ref().and_then(created);
        let created = created.ok_or_else(unexpected)?;
        self.own.note(std::slice::from_ref(&created.id), self.now());
        Ok(Created {
            left_out,
            has_estimate,
            ..created
        })
    }

    /// What to send, what this work type lacks, and whether the estimate is in it.
    async fn prepared(
        &self,
        story: &NewStory,
    ) -> Result<(serde_json::Map<String, Value>, Vec<String>, bool), PortError> {
        let kinds = self.kinds(&story.project).await?;
        let kind = kinds.iter().find(|kind| kind.name == story.kind);
        let kind = kind.ok_or_else(|| gone(&story.project, &story.kind))?;
        let fields = self.fields(&story.project, kind).await?;
        let (_, cannot) = fields.to_fill_in(&anyone());
        if !cannot.is_empty() {
            return Err(PortError::Refused(cannot_fill_in(&cannot, &kind.name)));
        }
        let estimate = match story.estimate {
            Some(points) => {
                let field = self.outline().await?.estimate;
                field.and_then(|id| fields.estimate(&id, points))
            }
            None => None,
        };
        let has_estimate = estimate.is_some();
        let (values, left_out) = fields.fill(story, kind, self.me, estimate)?;
        Ok((values, left_out, has_estimate))
    }

    async fn kinds(&self, project: &str) -> Result<Vec<Kind>, PortError> {
        let path = format!("{CREATE}/createmeta/{project}/issuetypes");
        let found = all(self.client, &path, &["issueTypes", "results", "values"]).await?;
        let kinds = kinds(&found);
        if kinds.is_empty() {
            return Err(PortError::Refused(format!(
                "Jira offers no work types in {project}. Your account may not create stories \
                 there. Ask a Jira administrator."
            )));
        }
        Ok(kinds)
    }

    async fn fields(&self, project: &str, kind: &Kind) -> Result<Fields, PortError> {
        let path = format!("{CREATE}/createmeta/{project}/issuetypes/{}", kind.id);
        let found = all(self.client, &path, &["fields", "results", "values"]).await?;
        // Each work type has at least a title.
        if found.is_empty() {
            return Err(unexpected());
        }
        Ok(Fields::new(&found))
    }

    /// `NotYet` if the board doesn't know the story, which can change soon after it
    /// was created. By the status, because Jira may say so in any language.
    pub async fn estimate(&self, id: &IssueId, points: f32) -> Result<(), PortError> {
        let path = format!("/rest/agile/1.0/issue/{id}/estimation");
        let board = self.board.to_string();
        let query = [("boardId", board.as_str())];
        let body = json!({"value": points.to_string()});
        let turn = self.client.turn(self.limit).await?;
        self.own.note(std::slice::from_ref(id), self.now());
        let sent = self
            .client
            .change(turn, (Method::PUT, &path, &query), &body, self.limit);
        sent.await
            .map(drop)
            .map_err(|failure| match (failure.status, failure.error) {
                (Some(400 | 404), PortError::Refused(why)) => PortError::NotYet(why),
                (_, error) => error,
            })
    }
}

/// Looks through the stories of the user since then. Jira can't search for a mark.
pub(super) async fn find(
    client: &Client,
    project: &str,
    marks: &[Uuid],
    since: Timestamp,
) -> Result<Option<(Uuid, Created)>, PortError> {
    if !is_key(project) {
        return Err(PortError::Refused(format!(
            "\"{project}\" is not the key of a project."
        )));
    }
    // Relative, because Jira would read a time in the time zone of the user.
    let minutes = Timestamp::now().duration_since(since).as_mins().max(0) + CLOCKS_DIFFER;
    let jql = format!(
        "project = \"{project}\" AND creator = currentUser() \
         AND created >= -{minutes}m ORDER BY created DESC"
    );
    let mut body = json!({
        "jql": jql, "fields": ["summary"], "properties": [MARK], "maxResults": 100,
    });
    for _ in 0..MOST_PAGES {
        let mut page: Value = client.read_by_post(Question::SEARCH, &body).await?;
        let issues = list(&mut page, "/issues")?;
        let found = issues.iter().find_map(|issue| {
            let mark = issue["properties"][MARK]["id"].as_str()?;
            let mark = marks.iter().find(|one| one.to_string() == mark)?;
            Some((*mark, created(issue)))
        });
        match found {
            Some((mark, Some(story))) => return Ok(Some((mark, story))),
            // It's there, so nobody may think that it isn't.
            Some((_, None)) => return Err(unexpected()),
            None => {}
        }
        match page["nextPageToken"].as_str() {
            Some(next) => body["nextPageToken"] = json!(next),
            None => return Ok(None),
        }
    }
    Err(unexpected())
}

fn created(issue: &Value) -> Option<Created> {
    Some(Created {
        id: issue_id(issue)?,
        key: StoryKey(text(&issue["key"])?),
        left_out: Vec::new(),
        has_estimate: false,
    })
}

/// People who can be given work in the project.
pub(super) async fn people(client: &Client, project: &str) -> Result<Vec<Choice>, PortError> {
    let query = [("project", project), ("maxResults", PAGE)];
    let found: Vec<Value> = client.get(PEOPLE, &query).await?;
    let is_person = |x: &&Value| x["active"] != false && x["accountType"] != "app";
    let people = found.iter().filter(is_person).filter_map(|person| {
        let via = text(&person["accountId"])?;
        let label = text(&person["displayName"]).unwrap_or_else(|| via.clone());
        Some(Choice { via, label })
    });
    Ok(people.collect())
}

/// Stands for people who were picked earlier.
fn anyone() -> [Choice; 1] {
    [Choice {
        via: String::new(),
        label: String::new(),
    }]
}

/// All entries of a list that is read by position. Jira's documentation and Jira
/// use different names for it.
async fn all(client: &Client, path: &str, names: &[&str]) -> Result<Vec<Value>, PortError> {
    let mut entries: Vec<Value> = Vec::new();
    for _ in 0..MOST_PAGES {
        let start = entries.len().to_string();
        let query = [("startAt", start.as_str()), ("maxResults", PAGE)];
        let mut page: Value = client.get(path, &query).await?;
        let name = names.iter().find(|name| page[**name].is_array());
        let name = name.ok_or_else(unexpected)?;
        let part = list(&mut page, &format!("/{name}"))?;
        let is_last = part.is_empty() || page["isLast"] == true;
        entries.extend(part);
        let total = number(&page["total"]).and_then(|x| usize::try_from(x).ok());
        if is_last || total.is_none_or(|total| entries.len() >= total) {
            return Ok(entries);
        }
    }
    Err(unexpected())
}

fn is_key(project: &str) -> bool {
    let is_part = |c: char| c.is_ascii_alphanumeric() || c == '_';
    !project.is_empty() && project.chars().all(is_part)
}

fn no_project() -> PortError {
    let text = "This board belongs to no project, so cruisectl doesn't know where to create \
                a story. Create it in your browser instead.";
    PortError::Refused(text.into())
}

fn gone(project: &str, kind: &str) -> PortError {
    PortError::Refused(format!(
        "{project} has no work type {kind} any more. Pick another one."
    ))
}
