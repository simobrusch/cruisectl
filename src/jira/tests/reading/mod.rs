//! Reading the board against a small Jira that holds data.

mod boards;
mod changes;
mod gaps;
mod kanban;
mod large;
mod missing;
mod moves;
mod odd;
mod pages;
mod rhythm;
mod rights;
mod trouble;
mod whole;

use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;
use tokio::time::advance;

use super::*;
use crate::domain::{IssueId, Person, Story};
use crate::jira::JiraCloud;
use crate::jira::fake::Seen;
use crate::jira::fake::data::{Data, TestClock};
use crate::ports::{Ask, Fetched, Jira, JiraData};

const LISTS: &str = "/rest/software/1.0/board/7";
/// The pause of the engine while someone looks.
const PAUSE: Duration = Duration::from_secs(20);

pub(super) struct Reader {
    pub(super) fake: Fake,
    pub(super) jira: JiraCloud,
    pub(super) clock: TestClock,
}

impl Reader {
    /// Nothing is read yet.
    pub(super) fn new(data: Data) -> Self {
        let clock = data.clock.clone();
        let fake = Fake::start();
        fake.hold(data);
        let me = Person {
            id: "alex-1".into(),
            name: "Alex".into(),
        };
        let time = clock.clone();
        let jira = JiraCloud::new(client(&fake), SITE, me, 7, Arc::default());
        let jira = jira.with_clock(Box::new(move || time.running()));
        Self { fake, jira, clock }
    }

    /// Everything is read, and the next fetch has checked it.
    async fn with(data: Data) -> (Self, JiraData) {
        let (reader, data) = Self::once(data).await;
        reader.next().await;
        (reader, data)
    }

    /// Everything is read once.
    pub(super) async fn once(data: Data) -> (Self, JiraData) {
        let reader = Self::new(data);
        let fetched = reader.jira.fetch(&Ask::everything()).await;
        let fetched = fetched.expect("should read");
        assert_eq!(fetched.problems, Vec::<String>::new());
        (reader, fetched.data.expect("data"))
    }

    async fn try_next(&self) -> Result<Fetched, PortError> {
        advance(PAUSE).await;
        self.jira.fetch(&Ask::default()).await
    }

    /// The next answer of a normal sync.
    pub(super) async fn next(&self) -> Fetched {
        self.try_next().await.expect("should read")
    }

    /// The requests of a fetch, without those of the fetches before.
    async fn requests_of_next(&self) -> Vec<Seen> {
        let before = self.fake.seen().len();
        self.next().await;
        self.fake.seen().split_off(before)
    }

    fn break_list(&self, list: &str, reply: Reply) {
        let path = format!("{LISTS}/{list}");
        self.fake.edit(|data| {
            data.broken.insert(path, reply);
        });
    }
}

/// The numbers of the stories in a sprint or in the backlog, in rank order.
fn order(data: &JiraData, sprint: Option<u64>) -> Vec<String> {
    let keys = crate::domain::ranked(&data.stories, sprint);
    keys.into_iter().map(|key| key.0).collect()
}

fn find<'a>(data: &'a JiraData, id: &str) -> &'a Story {
    let mut stories = data.stories.iter();
    stories.find(|story| story.id.0 == id).expect("a story")
}

fn param(seen: &Seen, name: &str) -> Vec<String> {
    let pairs = seen.url.query_pairs();
    pairs
        .filter(|(other, _)| other == name)
        .map(|(_, value)| value.into_owned())
        .collect()
}

/// Whether this request asks for the IDs of all stories.
fn is_for_ids(seen: &Seen) -> bool {
    param(seen, "fields") == ["id"]
}

fn page(numbers: &[u64], next: Option<&str>) -> Reply {
    let issue = |n: &u64| json!({"id": (10_000 + n).to_string(), "key": format!("PAY-{n}")});
    let issues: Vec<Value> = numbers.iter().map(issue).collect();
    let mut page = json!({ "issues": issues });
    if let Some(next) = next {
        page["nextPageToken"] = json!(next);
    }
    Reply::json(200, &page)
}

fn trouble() -> Reply {
    Reply::text(500, "")
}

fn status(id: &str, name: &str) -> Value {
    json!({"id": id, "name": name})
}
