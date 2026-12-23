//! Reads what a board looks like: its columns, sprints and estimates.

use jiff::Timestamp;
use jiff::tz::TimeZone;
use serde_json::Value;

use super::client::{Client, NotRead};
use super::cursor::{few_at_once, values};
use super::rights::{Rights, rights};
use super::wire::{ends_all, list, number, text, unexpected};
use crate::domain::{BoardKind, Column, Denied, Sprint, StatusId};
use crate::ports::PortError;

const BOARDS: &str = "/rest/agile/1.0/board";

/// A board that the user can pick.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BoardChoice {
    pub id: u64,
    pub name: String,
    pub has_sprints: bool,
}

#[derive(Clone, Debug)]
pub(super) struct Board {
    pub columns: Vec<Column>,
    pub parts: Parts,
    /// Whether Jira told the parts. Otherwise they are old or guessed.
    pub has_told_parts: bool,
    /// Whether Jira never told the parts.
    pub is_guess: bool,
    pub problem: Option<String>,
    pub denied: Vec<Denied>,
    /// The number of the field with the order. Without it, Jira takes its own.
    pub rank_field: Option<u64>,
    /// The key of its project. A board can also belong to a person.
    pub project: Option<String>,
    kind: Value,
    estimate: Option<String>,
}

/// Where a board has stories.
#[derive(Clone, Copy, Debug)]
pub(super) struct Parts {
    pub sprints: bool,
    pub backlog: bool,
    estimates: bool,
}

impl Parts {
    fn all(has: bool) -> Self {
        Self {
            sprints: has,
            backlog: has,
            estimates: has,
        }
    }

    /// What is likely for a board whose parts are unknown. If it has no sprints
    /// after all, Jira says so when we ask.
    fn guess(kind: &Value) -> Self {
        Self::all(kind == "simple")
    }
}

impl Board {
    /// `old` helps out where something can't be read.
    pub async fn read(client: &Client, id: u64, old: Option<&Self>) -> Result<Self, PortError> {
        let path = format!("{BOARDS}/{id}/configuration");
        let mut found: Value = client.get(&path, &[]).await?;
        let columns = list(&mut found, "/columnConfig/columns")?;
        let kind = &found["type"];
        // A guess is made again: what was wrong before can be right now.
        let told = old.filter(|old| !old.is_guess);
        let was_told = old.is_none_or(|old| old.has_told_parts);
        let mut board = Self {
            columns: columns.iter().map(column).collect(),
            parts: told.map_or_else(|| Parts::guess(kind), |old| old.parts),
            has_told_parts: was_told,
            is_guess: told.is_none(),
            problem: old.and_then(|old| old.problem.clone()),
            denied: old.map(|old| old.denied.clone()).unwrap_or_default(),
            rank_field: number(&found["ranking"]["rankCustomFieldId"]),
            project: project(&found["location"]),
            kind: kind.clone(),
            estimate: estimate(&found["estimation"]),
        };
        board.update_parts(client, id).await?;
        if let Some((problem, denied)) = limits(client, board.project.as_deref()).await? {
            board.problem = problem;
            board.denied = denied;
        }
        Ok(board)
    }

    /// Keeps the old parts if Jira doesn't tell them.
    pub async fn update_parts(&mut self, client: &Client, id: u64) -> Result<(), PortError> {
        match parts(client, id, &self.kind).await {
            Ok(parts) => {
                self.parts = parts;
                self.has_told_parts = true;
                self.is_guess = false;
            }
            Err(error) if ends_all(&error) => return Err(error),
            Err(error) => {
                if self.has_told_parts {
                    tracing::warn!("the features of the board are unknown: {error}");
                }
                self.has_told_parts = false;
            }
        }
        Ok(())
    }

    /// Where its stories are. While Jira hasn't told, there may be a backlog.
    pub fn kind(&self) -> BoardKind {
        if self.parts.sprints {
            BoardKind::Sprints
        } else if self.parts.backlog || self.is_guess {
            BoardKind::ColumnsAndBacklog
        } else {
            BoardKind::Columns
        }
    }

    /// The field with the estimate in points, if the board has one.
    pub fn estimate(&self) -> Option<&str> {
        let estimate = self.estimate.as_deref();
        estimate.filter(|_| self.parts.estimates)
    }
}

/// All boards that show stories of the project.
pub async fn boards(client: &Client, project: &str) -> Result<Vec<BoardChoice>, PortError> {
    let found = values(client, BOARDS, &[("projectKeyOrId", project)]).await?;
    let mut choices = Vec::new();
    few_at_once(
        found.into_iter().enumerate().collect(),
        |(at, board): (usize, Value)| async move { Ok((at, choice(client, &board).await?)) },
        |choice| {
            choices.push(choice);
            Ok(())
        },
    )
    .await?;
    choices.sort_by_key(|(at, _)| *at);
    Ok(choices.into_iter().filter_map(|(_, board)| board).collect())
}

async fn choice(client: &Client, board: &Value) -> Result<Option<BoardChoice>, PortError> {
    let Some(id) = number(&board["id"]) else {
        return Ok(None);
    };
    let kind = &board["type"];
    let parts = match parts(client, id, kind).await {
        Err(error) if ends_all(&error) => return Err(error),
        parts => parts.unwrap_or_else(|_| Parts::guess(kind)),
    };
    Ok(Some(BoardChoice {
        id,
        name: text(&board["name"]).unwrap_or_else(|| format!("Board {id}")),
        has_sprints: parts.sprints,
    }))
}

fn column(column: &Value) -> Column {
    let statuses = column["statuses"].as_array().into_iter().flatten();
    Column {
        name: text(&column["name"]).unwrap_or_else(|| "(no name)".into()),
        statuses: statuses
            .filter_map(|status| text(&status["id"]).map(StatusId))
            .collect(),
    }
}

/// The field becomes a part of a query and has to name a single one. Those of
/// Jira's own that can be here hold seconds, not points.
fn estimate(estimation: &Value) -> Option<String> {
    let field = text(&estimation["field"]["fieldId"])?;
    let number = field.strip_prefix("customfield_")?;
    let is_plain = number.chars().all(|c| c.is_ascii_digit());
    (is_plain && estimation["type"] == "field").then_some(field)
}

/// A scrum board has all parts. Others can turn them off, also those of
/// team-managed projects, which are called "simple".
async fn parts(client: &Client, id: u64, kind: &Value) -> Result<Parts, PortError> {
    if kind == "scrum" {
        return Ok(Parts::all(true));
    }
    let path = format!("{BOARDS}/{id}/features");
    let mut found: Value = client.get(&path, &[]).await?;
    let features = list(&mut found, "/features")?;
    let has = |name| state(&features, name).map(|state| state == "ENABLED");
    Ok(Parts {
        // Without a name that we know, the answer doesn't mean "no".
        sprints: has("sprints").ok_or_else(unexpected)?,
        backlog: has("backlog").unwrap_or_default(),
        estimates: has("estimation").unwrap_or_default(),
    })
}

/// Whether a feature is on. The documentation calls it `SPRINTS` in one field,
/// and Jira answers with `jsw.agility.sprints` in another.
fn state<'a>(features: &'a [Value], name: &str) -> Option<&'a Value> {
    let documented = name.to_uppercase();
    let real = format!("jsw.agility.{name}");
    let is_it = |x: &&Value| x["feature"] == *real || x["boardFeature"] == *documented;
    features.iter().find(is_it).map(|x| &x["state"])
}

fn project(location: &Value) -> Option<String> {
    let names = ["key", "projectKey", "projectKeyOrId"];
    names.iter().find_map(|name| text(&location[*name]))
}

/// The problem to show, if there is one, and what the user may not do.
type Limits = (Option<String>, Vec<Denied>);

/// Jira doesn't refuse lists of stories that the user may not see, they are
/// just empty. So this asks. `None` if it stays unknown.
async fn limits(client: &Client, project: Option<&str>) -> Result<Option<Limits>, PortError> {
    let Some(project) = project else {
        return Ok(Some((None, Vec::new())));
    };
    let Rights { can_see, denied } = match rights(client, project).await {
        Ok(rights) => rights,
        Err(error) if ends_all(&error) => return Err(error),
        Err(error) => {
            tracing::warn!("the permissions are unknown: {error}");
            return Ok(None);
        }
    };
    let problem = (!can_see).then(|| {
        format!(
            "Your account can't see the stories of {project} in Jira. \
             Ask an administrator for access."
        )
    });
    let denied = denied.into_iter().map(|right| Denied {
        project: project.into(),
        right,
    });
    Ok(Some((problem, denied.collect())))
}

/// The active and the future sprints, in Jira's order: active ones first.
pub(super) async fn sprints(client: &Client, board: u64) -> Result<Vec<Sprint>, NotRead> {
    let path = format!("{BOARDS}/{board}/sprint");
    let found = values(client, &path, &[("state", "active,future")]).await?;
    let mut sprints: Vec<Sprint> = Vec::new();
    for sprint in found.iter().filter_map(sprint) {
        // The pages can shift while they are read.
        if sprints.iter().all(|other| other.id != sprint.id) {
            sprints.push(sprint);
        }
    }
    Ok(sprints)
}

fn sprint(sprint: &Value) -> Option<Sprint> {
    let id = number(&sprint["id"])?;
    let ends = sprint["endDate"].as_str().and_then(|x| x.parse().ok());
    Some(Sprint {
        id,
        name: text(&sprint["name"]).unwrap_or_else(|| format!("Sprint {id}")),
        goal: text(&sprint["goal"]).unwrap_or_default(),
        ends: ends.map(|ends: Timestamp| TimeZone::UTC.to_datetime(ends).date()),
        active: sprint["state"] == "active",
    })
}
