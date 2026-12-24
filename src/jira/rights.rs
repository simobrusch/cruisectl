//! What the user may do in a project.

use serde_json::Value;

use super::client::Client;
use super::wire::ends_all;
use crate::domain::{Denied, Right};
use crate::ports::PortError;

const PERMISSIONS: &str = "/rest/api/3/mypermissions";
const SEE: &str = "BROWSE_PROJECTS";
const TRANSITION: &str = "TRANSITION_ISSUES";
const SCHEDULE: &str = "SCHEDULE_ISSUES";
const EDIT: &str = "EDIT_ISSUES";
const SPRINTS: &str = "MANAGE_SPRINTS_PERMISSION";
/// What a change needs. Some sites ask for more than Jira's manual says, and
/// then Jira itself refuses the change.
const NEEDS: [(Right, &[&str]); 4] = [
    (Right::Move, &[TRANSITION]),
    (Right::Rank, &[SCHEDULE]),
    (Right::Plan, &[SCHEDULE, EDIT]),
    (Right::Sprints, &[SPRINTS]),
];

/// As far as Jira tells: only a clear no is one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rights {
    pub can_see: bool,
    pub denied: Vec<Right>,
}

pub async fn rights(client: &Client, project: &str) -> Result<Rights, PortError> {
    let names = [SEE, TRANSITION, SCHEDULE, EDIT, SPRINTS].join(",");
    let query = [("projectKey", project), ("permissions", &names)];
    // Jira hides that a project exists from those who may not see it.
    let found: Option<Value> = match client.read(PERMISSIONS, &query).await {
        Ok(found) => Some(found),
        // It can also stand for a login that Jira doesn't take.
        Err(failure) if failure.status == Some(404) && !ends_all(&failure.error) => None,
        Err(failure) => return Err(failure.error),
    };
    let lacks = |name: &str| {
        let says_no = |x: &Value| x["permissions"][name]["havePermission"] == false;
        found.as_ref().is_none_or(says_no)
    };
    let denied = NEEDS.into_iter();
    let denied = denied.filter(|(_, names)| names.iter().any(|name| lacks(name)));
    Ok(Rights {
        can_see: !lacks(SEE),
        denied: denied.map(|(right, _)| right).collect(),
    })
}

/// What the user may not do in projects whose stories they can see.
pub async fn denied(client: &Client, projects: &[String]) -> Result<Vec<Denied>, PortError> {
    let mut all = Vec::new();
    for project in projects {
        let found = match rights(client, project).await {
            Ok(found) => found,
            Err(error) if ends_all(&error) => return Err(error),
            Err(error) => {
                tracing::warn!("the permissions are unknown: {error}");
                continue;
            }
        };
        // Jira has just shown a story of it, so this answer is no clear no.
        if !found.can_see {
            continue;
        }
        all.extend(found.denied.into_iter().map(|right| Denied {
            project: project.clone(),
            right,
        }));
    }
    Ok(all)
}
