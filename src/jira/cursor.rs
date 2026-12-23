//! Reads lists that come in pages. A page can be smaller than asked for, so its
//! size never says whether it's the last one.

use std::collections::HashSet;
use std::sync::{Mutex, PoisonError};

use serde_json::Value;

use super::client::{Client, NotRead};
use super::wire::{ends_all, list};
use crate::ports::PortError;

const MOST_PAGES: usize = 100;

/// What a list held, as far as it could be read.
pub(super) struct Listed {
    pub items: Vec<Value>,
    pub end: End,
}

pub(super) enum End {
    Complete,
    /// The list is longer than what we read.
    Cut,
    Failed(NotRead),
}

/// Reads a list of stories. An error means that nothing else has to be asked.
/// `is_enough` gets each page as soon as it's there, and can end the reading.
pub(super) async fn issues(
    client: &Client,
    path: &str,
    query: &[(&str, &str)],
    mut is_enough: impl FnMut(&[Value]) -> bool,
) -> Result<Listed, PortError> {
    let mut items = Vec::new();
    let mut tokens = HashSet::new();
    let mut token: Option<String> = None;
    for _ in 0..MOST_PAGES {
        let mut query = query.to_vec();
        query.extend(token.as_deref().map(|token| ("nextPageToken", token)));
        let page = client.read::<Value>(path, &query).await;
        let page = page.and_then(|mut page| {
            let next = page["nextPageToken"].as_str().map(String::from);
            Ok((list(&mut page, "/issues")?, next))
        });
        let (found, next) = match page {
            Ok(page) => page,
            Err(failure) if ends_all(&failure.error) => return Err(failure.error),
            Err(failure) => {
                let end = End::Failed(failure);
                return Ok(Listed { items, end });
            }
        };
        let is_enough = is_enough(&found);
        items.extend(found);
        let Some(next) = next.filter(|next| !next.is_empty()) else {
            let end = End::Complete;
            return Ok(Listed { items, end });
        };
        if is_enough {
            break;
        }
        if !tokens.insert(next.clone()) {
            let text = "Jira sent the same page again and again. Try again later.";
            let end = End::Failed(PortError::Other(text.into()).into());
            return Ok(Listed { items, end });
        }
        token = Some(next);
    }
    let end = End::Cut;
    Ok(Listed { items, end })
}

/// Reads a list of boards or sprints, whose pages are counted.
pub(super) async fn values(
    client: &Client,
    path: &str,
    query: &[(&str, &str)],
) -> Result<Vec<Value>, NotRead> {
    let mut items: Vec<Value> = Vec::new();
    for _ in 0..MOST_PAGES {
        let start = items.len().to_string();
        let mut query = query.to_vec();
        query.extend([("startAt", start.as_str()), ("maxResults", "50")]);
        let mut page: Value = client.read(path, &query).await?;
        let found = list(&mut page, "/values")?;
        let is_last = found.is_empty() || page["isLast"] == true;
        items.extend(found);
        if is_last {
            return Ok(items);
        }
    }
    tracing::warn!("a list of boards or sprints is too long, so the rest is left out");
    Ok(items)
}

/// Does the jobs, a few at a time: the client allows few requests at once, and
/// one of these stays free for a change by the user. `take` gets each result as
/// soon as it's there. An error ends all.
pub(super) async fn few_at_once<J, R, F>(
    jobs: Vec<J>,
    work: impl Fn(J) -> F,
    take: impl FnMut(R) -> Result<(), PortError>,
) -> Result<(), PortError>
where
    F: Future<Output = Result<R, PortError>>,
{
    let jobs = Mutex::new(jobs.into_iter());
    let take = Mutex::new(take);
    let next = || jobs.lock().unwrap_or_else(PoisonError::into_inner).next();
    let worker = || async {
        while let Some(job) = next() {
            let result = work(job).await?;
            let mut take = take.lock().unwrap_or_else(PoisonError::into_inner);
            (*take)(result)?;
        }
        Ok::<_, PortError>(())
    };
    tokio::try_join!(worker(), worker(), worker())?;
    Ok(())
}
