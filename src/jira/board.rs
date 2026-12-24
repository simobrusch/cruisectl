//! Reads what a board looks like: its columns, sprints and estimates.

use jiff::Timestamp;
use jiff::tz::TimeZone;
use serde_json::Value;

use super::client::{Client, NotRead};
use super::cursor::{few_at_once, values};
use super::lists::Source;
use super::reading::path;
use super::rights::{Rights, rights};
use super::wire::{ends_all, list, number, text, unexpected};
use crate::domain::{BoardKind, Column, Denied, Limits, ON_BOARD, Sprint, StatusId};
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
    backlog: Option<Backlog>,
    estimates: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Backlog {
    /// Its stories are not on the board, whatever their status is.
    Apart,
    /// It is a column of the board, or we don't know whether it is there.
    Within,
}

impl Parts {
    const ALL: Self = Self {
        sprints: true,
        backlog: Some(Backlog::Apart),
        estimates: true,
    };

    const fn without_sprints(backlog: Option<Backlog>) -> Self {
        Self {
            sprints: false,
            backlog,
            estimates: false,
        }
    }

    /// What is likely for a board whose parts are unknown. If it has no sprints
    /// after all, Jira says so when we ask.
    fn guess(kind: &Value) -> Self {
        if kind == "simple" {
            Self::ALL
        } else {
            Self::without_sprints(Some(Backlog::Within))
        }
    }

    /// Whether stories can go into this list without a new status: a sprint,
    /// the board itself, or the backlog for `None`.
    pub fn can_plan(self, list: Option<u64>) -> bool {
        let is_board = list == Some(ON_BOARD);
        match self.backlog {
            _ if self.sprints => !is_board,
            Some(Backlog::Apart) => is_board || list.is_none(),
            Some(Backlog::Within) | None => false,
        }
    }

    /// All lists of the board.
    pub fn all_sources(self, sprints: &[Sprint]) -> Vec<Source> {
        if !self.sprints {
            return match self.backlog {
                Some(Backlog::Apart) => vec![Source::BesideBacklog, Source::Backlog],
                Some(Backlog::Within) => vec![Source::Board, Source::Backlog],
                None => vec![Source::Board],
            };
        }
        let sprints = sprints.iter().map(|sprint| Source::Sprint(sprint.id));
        sprints
            .chain(self.backlog.map(|_| Source::Backlog))
            .collect()
    }

    /// The lists that tell what is in a sprint, or in the backlog for `None`. A
    /// board that has only one list counts as a backlog, with its real one
    /// behind it.
    pub fn sources(self, list: Option<u64>) -> Vec<Source> {
        let is_apart = !self.sprints && self.backlog == Some(Backlog::Apart);
        match list {
            Some(ON_BOARD) if is_apart => vec![Source::BesideBacklog, Source::Backlog],
            // It was the board before that got sprints, so nothing is there.
            Some(ON_BOARD) => Vec::new(),
            Some(id) => vec![Source::Sprint(id)],
            None if self.sprints || is_apart => vec![Source::Backlog],
            None => self.all_sources(&[]),
        }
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
            columns: columns
                .iter()
                .map(|x| column(x, &found["columnConfig"]["constraintType"]))
                .collect(),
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
        if let Some((problem, denied)) = access(client, board.project.as_deref()).await? {
            board.problem = problem;
            board.denied = denied;
        }
        Ok(board)
    }

    /// Keeps the old parts if Jira doesn't tell them.
    pub async fn update_parts(&mut self, client: &Client, id: u64) -> Result<(), PortError> {
        match parts(client, id, &self.kind, &self.columns).await {
            Ok(parts) => {
                if self.has_unused_backlog() {
                    self.columns.remove(0);
                }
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

    /// Jira names the column of the backlog also if the board has none.
    fn has_unused_backlog(&self) -> bool {
        let first = self.columns.first();
        self.kind == "kanban" && first.is_some_and(|column| column.statuses.is_empty())
    }

    /// Jira refused to list its sprints. That tells nothing about the backlog.
    pub fn has_no_sprints(&mut self) {
        self.parts.sprints = false;
        self.parts.backlog = Some(Backlog::Within);
        self.is_guess = true;
    }

    /// Where its stories are. While Jira hasn't told, there may be a backlog.
    pub fn kind(&self) -> BoardKind {
        match self.parts.backlog {
            _ if self.parts.sprints => BoardKind::Sprints,
            _ if self.is_guess => BoardKind::Unclear,
            Some(Backlog::Apart) => BoardKind::ColumnsAndBacklog,
            Some(Backlog::Within) => BoardKind::BacklogColumn,
            None => BoardKind::Columns,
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
    let parts = match parts(client, id, kind, &[]).await {
        Err(error) if ends_all(&error) => return Err(error),
        parts => parts.unwrap_or_else(|_| Parts::guess(kind)),
    };
    Ok(Some(BoardChoice {
        id,
        name: text(&board["name"]).unwrap_or_else(|| format!("Board {id}")),
        has_sprints: parts.sprints,
    }))
}

fn column(column: &Value, constraint: &Value) -> Column {
    let statuses = column["statuses"].as_array().into_iter().flatten();
    Column {
        name: text(&column["name"]).unwrap_or_else(|| "(no name)".into()),
        statuses: statuses
            .filter_map(|status| text(&status["id"]).map(StatusId))
            .collect(),
        limits: limits(column, constraint),
    }
}

fn limits(column: &Value, constraint: &Value) -> Limits {
    let skips_sub_tasks = constraint == "issueCountExclSubs";
    if !skips_sub_tasks && constraint != "issueCount" {
        return Limits::default();
    }
    let limit = |name: &str| u32::try_from(column[name].as_u64()?).ok();
    Limits {
        least: limit("min"),
        most: limit("max"),
        skips_sub_tasks,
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

/// A scrum board has all parts, a Kanban board can have a backlog. The boards of
/// team-managed projects are called "simple" and can turn all of them off.
async fn parts(
    client: &Client,
    id: u64,
    kind: &Value,
    columns: &[Column],
) -> Result<Parts, PortError> {
    if kind == "scrum" {
        return Ok(Parts::ALL);
    }
    if kind == "kanban" {
        let first = columns.first();
        let may_have_one = first.is_some_and(|column| !column.statuses.is_empty());
        let has_one = may_have_one && has_backlog(client, id).await?;
        return Ok(Parts::without_sprints(has_one.then_some(Backlog::Within)));
    }
    let path = format!("{BOARDS}/{id}/features");
    let mut found: Value = client.get(&path, &[]).await?;
    let features = list(&mut found, "/features")?;
    let has = |name| state(&features, name).map(|state| state == "ENABLED");
    Ok(Parts {
        // Without a name that we know, the answer doesn't mean "no".
        sprints: has("sprints").ok_or_else(unexpected)?,
        backlog: has("backlog").unwrap_or_default().then_some(Backlog::Apart),
        estimates: has("estimation").unwrap_or_default(),
    })
}

/// The configuration doesn't tell whether its first column is the backlog. Jira
/// refuses to list the backlog of a board that has none.
async fn has_backlog(client: &Client, id: u64) -> Result<bool, PortError> {
    let path = path(id, Source::Backlog);
    let query = [("fields", "id"), ("maxResults", "1")];
    match client.read::<Value>(&path, &query).await {
        Ok(_) => Ok(true),
        Err(NotRead {
            status: Some(400), ..
        }) => Ok(false),
        Err(failure) => Err(failure.error),
    }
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
type Access = (Option<String>, Vec<Denied>);

/// Jira doesn't refuse lists of stories that the user may not see, they are
/// just empty. So this asks. `None` if it stays unknown.
async fn access(client: &Client, project: Option<&str>) -> Result<Option<Access>, PortError> {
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
