//! Keeps the board of one account up to date, with few requests.

use std::collections::HashSet;
use std::time::Duration;

use async_trait::async_trait;
use tokio::sync::Mutex;

use super::board::Board;
use super::client::Client;
use super::clock::{Clock, Moment, since_start};
use super::details;
use super::lists::{Known, List};
use super::round::Round;
use crate::domain::{IssueId, Person, Sprint, Status, StoryDetails, StoryKey};
use crate::ports::{
    Ask, Fetched, Jira, JiraData, Part, PortError, RankMove, Refusal, SprintMove, StatusMove,
};

/// While someone looks, the engine asks more often than this, otherwise less.
const IDS_EVERY: Duration = Duration::from_secs(40);
const BOARD_EVERY: Duration = Duration::from_secs(60 * 60);

pub struct JiraCloud {
    client: Client,
    /// The host name of Jira, for addresses that people open.
    site: String,
    me: Person,
    board: u64,
    clock: Clock,
    state: Mutex<State>,
}

/// What we know from the fetches so far. A fetch can be given up while it waits
/// for Jira, and then the next one goes on from what this has.
#[derive(Default)]
pub(super) struct State {
    pub board: Option<(Board, Moment)>,
    pub sprints: Vec<Sprint>,
    pub lists: Vec<List>,
    pub known: Known,
    /// When all lists last told all their IDs. `None` if they have to do it
    /// again now.
    pub ids: Option<Moment>,
    /// The stories of the last answer that were in no list any more and were
    /// looked for since.
    pub sought: HashSet<IssueId>,
    pub answer: Option<JiraData>,
    /// What the last answer lacked.
    pub missing: Vec<Part>,
}

impl State {
    pub fn needs_board(&self, now: Moment) -> bool {
        let read = self.board.as_ref().map(|(_, at)| *at);
        read.is_none_or(|at| now.since(at) >= BOARD_EVERY)
    }

    pub fn needs_ids(&self, now: Moment) -> bool {
        self.ids.is_none_or(|at| now.since(at) >= IDS_EVERY)
    }
}

impl JiraCloud {
    /// `me` is the owner of the login, as [`super::connect`] returns it.
    pub fn new(client: Client, site: &str, me: Person, board: u64) -> Self {
        Self {
            client,
            site: site.into(),
            me,
            board,
            clock: Box::new(since_start),
            state: Mutex::default(),
        }
    }

    #[cfg(test)]
    pub(super) fn with_clock(self, clock: Clock) -> Self {
        Self { clock, ..self }
    }
}

#[async_trait]
impl Jira for JiraCloud {
    async fn fetch(&self, ask: &Ask) -> Result<Fetched, PortError> {
        let mut state = self.state.lock().await;
        let now = Moment::now(&self.clock);
        let mut round = Round::new(&self.client, self.board, now, ask, &mut state);
        round.read().await?;
        Ok(round.finish(&self.me))
    }

    async fn details(
        &self,
        key: &StoryKey,
        known_comments: Option<u64>,
    ) -> Result<StoryDetails, PortError> {
        details::read(&self.client, &self.site, key, known_comments).await
    }

    async fn move_story(&self, _: &StatusMove) -> Result<Status, PortError> {
        not_yet()
    }

    async fn rank(&self, _: &RankMove) -> Result<(), PortError> {
        not_yet()
    }

    async fn set_sprint(&self, _: &SprintMove) -> Result<Vec<Refusal>, PortError> {
        not_yet()
    }
}

fn not_yet<T>() -> Result<T, PortError> {
    let text = "cruisectl can't change anything in Jira yet. Use your browser for this.";
    Err(PortError::Refused(text.into()))
}
