//! Reads the comments of a story, from the newest one on. What goes wrong here
//! must not hide the story itself.

use std::collections::HashSet;
use std::time::Duration;

use jiff::Timestamp;
use serde_json::Value;
use tokio::time::{Instant, timeout_at};

use super::client::Client;
use super::comment::shown_audience;
use super::details::blocks;
use super::wire::{list, number, text};
use crate::domain::{Person, RichComment};
use crate::ports::PortError;

const MOST_COMMENTS: usize = 1000;
/// Jira's own limit if nobody asks for another one.
const PER_PAGE: usize = 100;
/// In bytes, as the UI gets them. More would not fit into one message.
const ROOM: usize = 8 * 1024 * 1024;
/// For all pages. The engine waits for the whole story for 20 seconds, and after
/// that nothing of it would be left.
const LIMIT: Duration = Duration::from_secs(12);
const TOO_SLOW: &str = "Jira didn't answer in time.";

#[derive(Default)]
pub(super) struct Thread {
    /// Oldest first.
    pub comments: Vec<RichComment>,
    /// How many are left out.
    pub older: u64,
    /// As Jira counted them on the first page.
    pub total: u64,
    /// Why some are missing.
    pub problem: Option<String>,
}

/// If Jira still counts `known` comments, the first page is enough. Only a login
/// that doesn't work is an error, because nothing else would work either.
pub(super) async fn read(
    client: &Client,
    path: &str,
    known: Option<u64>,
) -> Result<Thread, PortError> {
    let end = Instant::now() + LIMIT;
    let mut reading = Reading::default();
    let mut problem = None;
    while reading.goes_on(known) {
        let page = timeout_at(end, page(client, path, reading.start));
        let page = page.await;
        match page.unwrap_or_else(|_| Err(PortError::NoAnswer(TOO_SLOW.into()))) {
            Ok(page) => reading.add(page),
            Err(error @ PortError::Login { .. }) => return Err(error),
            Err(error) => {
                problem = Some(error.to_string());
                break;
            }
        }
    }
    Ok(reading.end(problem))
}

struct Page {
    comments: Vec<Found>,
    total: Option<u64>,
}

struct Found {
    comment: RichComment,
    size: usize,
}

async fn page(client: &Client, path: &str, start: usize) -> Result<Page, PortError> {
    let most = PER_PAGE.min(MOST_COMMENTS - start).to_string();
    let start = start.to_string();
    let query = [
        ("orderBy", "-created"),
        ("startAt", &start),
        ("maxResults", &most),
    ];
    Ok(client.read_as(path, &query, read_page).await?)
}

fn read_page(mut page: Value) -> Result<Page, PortError> {
    let found = |value: &Value| {
        let comment = rich_comment(value);
        Found {
            size: serde_json::to_vec(&comment).map_or(ROOM, |json| json.len()),
            comment,
        }
    };
    Ok(Page {
        comments: list(&mut page, "/comments")?.iter().map(found).collect(),
        total: number(&page["total"]),
    })
}

#[derive(Default)]
struct Reading {
    /// Newest first.
    comments: Vec<RichComment>,
    seen: HashSet<String>,
    /// How many Jira told, also those that were there twice.
    start: usize,
    /// The bytes of all comments.
    size: usize,
    /// How many did not fit.
    dropped: u64,
    first_total: Option<u64>,
    /// `None` before the first page and while Jira doesn't say.
    total: Option<u64>,
}

impl Reading {
    fn goes_on(&self, known: Option<u64>) -> bool {
        let is_known = self.first_total.is_some() && self.first_total == known;
        let has_more = self.total.is_none_or(|total| to_u64(self.start) < total);
        has_more && !is_known && self.start < MOST_COMMENTS && self.dropped == 0
    }

    fn add(&mut self, page: Page) {
        self.first_total = self.first_total.or(page.total);
        self.start += page.comments.len();
        // An empty page is the last one, whatever the total says.
        self.total = if page.comments.is_empty() {
            Some(to_u64(self.start))
        } else {
            page.total
        };
        for found in page.comments {
            // They move to the next page when somebody adds one meanwhile.
            let id = &found.comment.id;
            if !id.is_empty() && !self.seen.insert(id.clone()) {
                continue;
            }
            if self.dropped > 0 || self.size + found.size > ROOM {
                self.dropped += 1;
            } else {
                self.size += found.size;
                self.comments.push(found.comment);
            }
        }
    }

    fn end(self, problem: Option<String>) -> Thread {
        let unread = self.total.unwrap_or(0).saturating_sub(to_u64(self.start));
        Thread {
            comments: self.comments.into_iter().rev().collect(),
            older: unread + self.dropped,
            total: self.first_total.unwrap_or(0),
            problem,
        }
    }
}

fn to_u64(count: usize) -> u64 {
    u64::try_from(count).unwrap_or(u64::MAX)
}

pub(super) fn rich_comment(comment: &Value) -> RichComment {
    let author = &comment["author"];
    let time = |name: &str| comment[name].as_str()?.parse::<Timestamp>().ok();
    RichComment {
        id: text(&comment["id"]).unwrap_or_default(),
        author: Person {
            id: text(&author["accountId"]).unwrap_or_default(),
            name: text(&author["displayName"]).unwrap_or_else(|| "Unknown".into()),
        },
        // Jira always has a time. An odd one must not hide the text.
        at: time("created")
            .or_else(|| time("updated"))
            .unwrap_or(Timestamp::UNIX_EPOCH),
        text: blocks(&comment["body"]),
        audience: shown_audience(comment),
    }
}
