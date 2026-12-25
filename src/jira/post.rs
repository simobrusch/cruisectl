//! What there is to write a comment or log time with, and what became of one
//! whose answer got lost.

use jiff::{SignedDuration, Timestamp};
use serde_json::Value;

use super::client::Client;
use super::comment::{
    EDIT_MARK, GONE, audience, digits, must_be_open, must_be_own, one, posted, project,
};
use super::create::MARK;
use super::details::path;
use super::memory::Memory;
use super::post_text::opened;
use super::thread::rich_comment;
use super::wire::{list, number, text, unexpected};
use super::worklog::{TIME_IS_OFF, Tracking, tracking};
use crate::domain::{Person, PostForm, PostKind, StoryKey};
use crate::ports::{LostPost, OpenPost, PortError, Posted};

const PERMISSIONS: &str = "/rest/api/3/mypermissions";
const PEOPLE: &str = "/rest/api/3/user/assignable/search";
/// Asks for this many people at once. Jira may send fewer.
const PAGE: &str = "200";
/// Nobody finds a name in a longer list.
const MOST_PEOPLE: usize = 1000;
const MOST_PAGES: usize = 50;
const PER_PAGE: &str = "100";
/// The clocks of Jira and of this computer differ a little.
const CLOCKS_DIFFER: SignedDuration = SignedDuration::from_mins(10);

pub(super) async fn open(
    client: &Client,
    memory: &Memory,
    me: &str,
    (key, kind): (&StoryKey, &PostKind),
) -> Result<OpenPost, PortError> {
    let is_time = *kind == PostKind::Time;
    let project = if is_time {
        text(&project(client, key).await?["key"]).unwrap_or_default()
    } else {
        must_be_open(client, key).await?
    };
    may(client, key, kind).await?;
    let day = match kind {
        PostKind::Time => match tracking(client, memory).await? {
            Tracking::On(day) => day,
            Tracking::Off => return Err(PortError::Refused(TIME_IS_OFF.into())),
        },
        _ => None,
    };
    let other = match kind {
        PostKind::Reply(id) | PostKind::Edit(id) => one(client, key, id).await?,
        PostKind::Comment | PostKind::Time => None,
    };
    let is_answer = matches!(kind, PostKind::Reply(_));
    if other.is_none() && matches!(kind, PostKind::Edit(_)) {
        return Err(PortError::Refused(GONE.into()));
    }
    let edited = match (kind, &other) {
        (PostKind::Edit(_), Some(comment)) => {
            must_be_own(comment, me)?;
            Some(opened(&comment["body"]).map_err(PortError::Refused)?)
        }
        _ => None,
    };
    let (people, note) = match people(client, &project).await {
        Ok(people) => (people, None),
        Err(why) => (
            Vec::new(),
            Some(format!("Nobody can be mentioned now: {why}")),
        ),
    };
    let is_gone = is_answer && other.is_none();
    let form = PostForm {
        audience: audience(other.as_ref().unwrap_or(&Value::Null))?,
        knows_readers: true,
        people,
        answered: other
            .filter(|_| is_answer)
            .map(|comment| rich_comment(&comment)),
        day,
        notes: note.into_iter().collect(),
    };
    Ok(OpenPost {
        form,
        opened: edited,
        is_gone,
    })
}

/// Only a clear no is one. For all else, Jira itself refuses it later.
async fn may(client: &Client, key: &StoryKey, kind: &PostKind) -> Result<(), PortError> {
    let (name, what) = match kind {
        PostKind::Comment | PostKind::Reply(_) => ("ADD_COMMENTS", "write comments"),
        PostKind::Edit(_) => ("EDIT_OWN_COMMENTS", "edit your comments"),
        PostKind::Time => ("WORK_ON_ISSUES", "log time"),
    };
    let query = [("issueKey", key.0.as_str()), ("permissions", name)];
    let found: Value = client.get(PERMISSIONS, &query).await?;
    if found["permissions"][name]["havePermission"] == false {
        return Err(PortError::Refused(format!(
            "You may not {what} in this project. Ask a Jira administrator."
        )));
    }
    Ok(())
}

/// The people of the project.
async fn people(client: &Client, project: &str) -> Result<Vec<Person>, PortError> {
    let (mut people, mut start) = (Vec::new(), 0);
    while start < MOST_PEOPLE {
        let from = start.to_string();
        let query = [
            ("project", project),
            ("startAt", &from),
            ("maxResults", PAGE),
        ];
        let page: Vec<Value> = client.get(PEOPLE, &query).await?;
        if page.is_empty() {
            break;
        }
        start += page.len();
        let is_person = |x: &&Value| x["active"] != false && x["accountType"] != "app";
        people.extend(page.iter().filter(is_person).filter_map(|person| {
            Some(Person {
                id: text(&person["accountId"])?,
                name: text(&person["displayName"])?,
            })
        }));
    }
    Ok(people)
}

/// Looks for our mark. Only what is ours is looked at.
pub(super) async fn find(
    client: &Client,
    me: &str,
    lost: &LostPost,
) -> Result<Option<Posted>, PortError> {
    match (&lost.kind, lost.started) {
        (PostKind::Edit(id), _) => find_edit(client, id, lost).await,
        (PostKind::Time, started) => {
            let started = started.unwrap_or(lost.since);
            let is_there = find_work(client, me, lost, started).await?;
            Ok(is_there.then_some(Posted::AsSaid))
        }
        (PostKind::Comment | PostKind::Reply(_), _) => find_comment(client, me, lost).await,
    }
}

async fn find_edit(
    client: &Client,
    id: &str,
    lost: &LostPost,
) -> Result<Option<Posted>, PortError> {
    let path = format!("/rest/api/3/comment/{}", digits(id)?);
    if !has_mark(client, &path, EDIT_MARK, lost).await? {
        return Ok(None);
    }
    // Jira has it for sure. Without this answer, only who sees it is unknown.
    let now = one(client, &lost.key, id).await.unwrap_or_else(|why| {
        tracing::warn!("could not read who sees a comment: {why}");
        None
    });
    let id = id.to_string();
    Ok(Some(posted(
        now.as_ref(),
        lost.audience.as_ref(),
        Some(&id),
    )))
}

/// From the newest one on, until they are older than ours can be.
async fn find_comment(
    client: &Client,
    me: &str,
    lost: &LostPost,
) -> Result<Option<Posted>, PortError> {
    let path = format!("{}/comment", path(&lost.key)?);
    let oldest = lost
        .since
        .saturating_sub(CLOCKS_DIFFER)
        .map_err(|_| unexpected())?;
    let mut start = 0;
    for _ in 0..MOST_PAGES {
        let from = start.to_string();
        let query = [
            ("orderBy", "-created"),
            ("startAt", &from),
            ("maxResults", PER_PAGE),
            ("expand", "properties"),
        ];
        let mut page: Value = client.get(&path, &query).await?;
        let comments = list(&mut page, "/comments")?;
        let created = |x: &Value| x["created"].as_str()?.parse::<Timestamp>().ok();
        let is_older = |x: &Value| created(x).is_some_and(|at| at < oldest);
        let is_mine = |x: &&Value| x["author"]["accountId"] == me;
        // Each of them can need a request of its own.
        for comment in comments.iter().filter(is_mine).filter(|x| !is_older(x)) {
            if is_ours(client, "/rest/api/3/comment", comment, lost).await? {
                return Ok(Some(posted(Some(comment), lost.audience.as_ref(), None)));
            }
        }
        start += comments.len();
        let is_old = comments.last().is_some_and(is_older);
        let is_all = number(&page["total"]).is_some_and(|total| start as u64 >= total);
        if comments.is_empty() || is_old || is_all {
            return Ok(None);
        }
    }
    Err(unexpected())
}

/// Among those that began at the same time.
async fn find_work(
    client: &Client,
    me: &str,
    lost: &LostPost,
    started: Timestamp,
) -> Result<bool, PortError> {
    let path = format!("{}/worklog", path(&lost.key)?);
    let begun = started.as_millisecond();
    let (after, before) = ((begun - 60_000).to_string(), (begun + 60_000).to_string());
    let mut start = 0;
    for _ in 0..MOST_PAGES {
        let from = start.to_string();
        let query = [
            ("startAt", from.as_str()),
            ("maxResults", PER_PAGE),
            ("startedAfter", &after),
            ("startedBefore", &before),
            ("expand", "properties"),
        ];
        let mut page: Value = client.get(&path, &query).await?;
        let entries = list(&mut page, "/worklogs")?;
        for entry in entries.iter().filter(|x| x["author"]["accountId"] == me) {
            if is_ours(client, &path, entry, lost).await? {
                return Ok(true);
            }
        }
        start += entries.len();
        let is_all = number(&page["total"]).is_none_or(|total| start as u64 >= total);
        if entries.is_empty() || is_all {
            return Ok(false);
        }
    }
    Err(unexpected())
}

/// `path` is where entries of this kind are. If the list left out the properties,
/// the entry is asked for them.
async fn is_ours(
    client: &Client,
    path: &str,
    entry: &Value,
    lost: &LostPost,
) -> Result<bool, PortError> {
    if let Some(properties) = entry["properties"].as_array() {
        let mark = lost.mark.to_string();
        let is_it = |x: &Value| x["key"] == MARK && x["value"]["id"] == mark.as_str();
        return Ok(properties.iter().any(is_it));
    }
    let id = text(&entry["id"]).ok_or_else(unexpected)?;
    has_mark(client, &format!("{path}/{}", digits(&id)?), MARK, lost).await
}

async fn has_mark(
    client: &Client,
    path: &str,
    key: &str,
    lost: &LostPost,
) -> Result<bool, PortError> {
    let path = format!("{path}/properties/{key}");
    match client.read::<Value>(&path, &[]).await {
        Ok(found) => Ok(found["value"]["id"] == lost.mark.to_string().as_str()),
        Err(failure) if failure.status == Some(404) => Ok(false),
        Err(failure) => Err(failure.error),
    }
}
