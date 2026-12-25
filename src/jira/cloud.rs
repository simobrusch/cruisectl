//! Keeps the board of one account up to date, with few requests, and changes it.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use jiff::Timestamp;
use tokio::sync::Mutex;
use uuid::Uuid;

use super::board::Board;
use super::client::Client;
use super::limit::Limit;
use super::lists::{Known, List};
use super::memory::Memory;
use super::outline::Outline;
use super::round::Round;
use super::writer::Writer;
use super::{create, details, post};
use crate::clock::{Clock, Moment, since_start};
use crate::domain::{
    Changed, Created, Denied, HistoryMark, IssueId, Landed, NewStory, OpenStory, Person, PostKind,
    Sprint, SprintContents, SprintFacts, Status, StoryChange, StoryDetails, StoryForm, StoryKey,
};
use crate::ports::{
    Ask, Fetched, Jira, JiraData, LostPost, NewPost, NewSprint, NotPosted, OpenPost, Part,
    PortError, Posted, RankMove, Refusal, SprintMove, SprintStart, StatusMove, Unplanned,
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
    memory: Arc<Memory>,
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
    pub fn new(client: Client, site: &str, me: Person, board: u64, memory: Arc<Memory>) -> Self {
        memory.keep_for(Some(&me.id));
        Self {
            client,
            site: site.into(),
            me,
            board,
            clock: Box::new(since_start),
            state: Mutex::default(),
            memory,
        }
    }

    /// Everything that one change needs.
    pub(crate) fn writer(&self, limit: Limit) -> Writer<'_> {
        Writer {
            client: &self.client,
            me: &self.me.id,
            board: self.board,
            clock: &self.clock,
            limit,
            memory: &self.memory,
            own: &self.memory.own,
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
        let read = round.read().await;
        let fetched = read.map(|()| round.finish(&self.me, &self.memory.own));
        if let Some(outline) = Outline::of_state(&state) {
            self.memory.keep_outline(outline);
        }
        fetched
    }

    async fn details(
        &self,
        key: &StoryKey,
        known_comments: Option<u64>,
    ) -> Result<StoryDetails, PortError> {
        details::read(
            (&self.client, &self.memory),
            &self.site,
            key,
            known_comments,
        )
        .await
    }

    async fn move_story(&self, change: &StatusMove) -> Result<Status, PortError> {
        self.writer(Limit::start()).move_story(change).await
    }

    async fn rank(&self, change: &RankMove) -> Result<(), PortError> {
        self.writer(Limit::start()).rank(change).await
    }

    async fn set_sprint(&self, change: &SprintMove) -> Result<Vec<Refusal>, Unplanned> {
        self.writer(Limit::start()).set_sprint(change).await
    }

    async fn form(
        &self,
        project: Option<&str>,
        kind: Option<&str>,
    ) -> Result<StoryForm, PortError> {
        self.writer(Limit::start()).form(project, kind).await
    }

    async fn create(&self, story: &NewStory) -> Result<Created, PortError> {
        self.writer(Limit::start()).create(story).await
    }

    async fn estimate(&self, id: &IssueId, points: f32) -> Result<(), PortError> {
        self.writer(Limit::start()).estimate(id, points).await
    }

    async fn find_created(
        &self,
        project: &str,
        marks: &[Uuid],
        since: Timestamp,
    ) -> Result<Option<(Uuid, Created)>, PortError> {
        create::find(&self.client, project, marks, since).await
    }

    async fn open_story(&self, key: &StoryKey) -> Result<OpenStory, PortError> {
        let limit = Limit::start();
        self.writer(limit).open_story(key, &self.site).await
    }

    async fn edit_story(&self, change: &StoryChange) -> Result<Changed, PortError> {
        self.writer(Limit::start()).edit_story(change).await
    }

    async fn history_mark(&self, key: &StoryKey) -> Result<Option<HistoryMark>, PortError> {
        self.writer(Limit::start()).history_mark(key).await
    }

    async fn find_change(&self, change: &StoryChange) -> Result<Landed, PortError> {
        self.writer(Limit::start()).find_change(change).await
    }

    async fn take_back(&self, key: &StoryKey, mark: Uuid, is_sure: bool) -> Result<(), PortError> {
        let writer = self.writer(Limit::start());
        writer.take_back(key, mark, is_sure).await
    }

    async fn open_post(&self, key: &StoryKey, kind: &PostKind) -> Result<OpenPost, PortError> {
        post::open(&self.client, &self.memory, &self.me.id, (key, kind)).await
    }

    async fn post(&self, post: &NewPost) -> Result<Posted, NotPosted> {
        self.writer(Limit::start()).post(post).await
    }

    async fn find_post(&self, lost: &LostPost) -> Result<Option<Posted>, PortError> {
        post::find(&self.client, &self.me.id, lost).await
    }

    async fn sprints(&self) -> Result<Vec<SprintFacts>, PortError> {
        self.writer(Limit::start()).sprints().await
    }

    async fn sprint(&self, id: u64) -> Result<SprintFacts, PortError> {
        self.writer(Limit::start()).sprint(id).await
    }

    async fn sprint_contents(&self, id: u64) -> Result<SprintContents, PortError> {
        self.writer(Limit::start()).sprint_contents(id).await
    }

    async fn denied(&self, projects: &[String]) -> Result<Vec<Denied>, PortError> {
        super::rights::denied(&self.client, projects).await
    }

    async fn create_sprint(&self, sprint: &NewSprint) -> Result<(), PortError> {
        self.writer(Limit::start()).create_sprint(sprint).await
    }

    async fn start_sprint(&self, start: &SprintStart) -> Result<(), PortError> {
        self.writer(Limit::start()).start_sprint(start).await
    }

    async fn drop_from_sprint(
        &self,
        sprint: u64,
        stories: &[IssueId],
    ) -> Result<Vec<IssueId>, PortError> {
        self.writer(Limit::start())
            .drop_from_sprint(sprint, stories)
            .await
    }

    async fn close_sprint(&self, sprint: &SprintFacts) -> Result<(), PortError> {
        self.writer(Limit::start()).close_sprint(sprint).await
    }
}
