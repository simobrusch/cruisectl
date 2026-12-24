//! Stands in for services that are not set up.

use std::sync::Arc;

use async_trait::async_trait;
use jiff::Timestamp;
use uuid::Uuid;

use super::{
    Agents, Ask, Fetched, Jira, NewSprint, PortError, Ports, RankMove, Refusal, SprintMove,
    SprintStart, StatusMove, Unplanned,
};
use crate::domain::{
    Created, Denied, IssueId, NewStory, Session, SprintContents, SprintFacts, Status, StoryDetails,
    StoryForm, StoryKey,
};

/// Ports that answer every call with [`PortError::NotConnected`].
pub fn not_connected() -> Ports {
    Ports {
        jira: Arc::new(NotConnected),
        github: Arc::new(NotConnected),
        hands: Arc::new(NotConnected),
        agents: Arc::new(NotConnected),
    }
}

pub(super) struct NotConnected;

impl NotConnected {
    pub(super) fn refuse<T, E: From<PortError>>(service: &'static str) -> Result<T, E> {
        let next = String::new();
        Err(PortError::NotConnected { service, next }.into())
    }
}

#[async_trait]
impl Jira for NotConnected {
    async fn fetch(&self, _: &Ask) -> Result<Fetched, PortError> {
        Self::refuse("Jira")
    }

    async fn details(&self, _: &StoryKey, _: Option<u64>) -> Result<StoryDetails, PortError> {
        Self::refuse("Jira")
    }

    async fn move_story(&self, _: &StatusMove) -> Result<Status, PortError> {
        Self::refuse("Jira")
    }

    async fn rank(&self, _: &RankMove) -> Result<(), PortError> {
        Self::refuse("Jira")
    }

    async fn set_sprint(&self, _: &SprintMove) -> Result<Vec<Refusal>, Unplanned> {
        Self::refuse("Jira")
    }

    async fn form(&self, _: Option<&str>, _: Option<&str>) -> Result<StoryForm, PortError> {
        Self::refuse("Jira")
    }

    async fn create(&self, _: &NewStory) -> Result<Created, PortError> {
        Self::refuse("Jira")
    }

    async fn estimate(&self, _: &IssueId, _: f32) -> Result<(), PortError> {
        Self::refuse("Jira")
    }

    async fn find_created(
        &self,
        _: &str,
        _: &[Uuid],
        _: Timestamp,
    ) -> Result<Option<(Uuid, Created)>, PortError> {
        Self::refuse("Jira")
    }

    async fn take_back(&self, _: &StoryKey, _: Uuid, _: bool) -> Result<(), PortError> {
        Self::refuse("Jira")
    }

    async fn sprints(&self) -> Result<Vec<SprintFacts>, PortError> {
        Self::refuse("Jira")
    }

    async fn sprint(&self, _: u64) -> Result<SprintFacts, PortError> {
        Self::refuse("Jira")
    }

    async fn sprint_contents(&self, _: u64) -> Result<SprintContents, PortError> {
        Self::refuse("Jira")
    }

    async fn denied(&self, _: &[String]) -> Result<Vec<Denied>, PortError> {
        Self::refuse("Jira")
    }

    async fn create_sprint(&self, _: &NewSprint) -> Result<(), PortError> {
        Self::refuse("Jira")
    }

    async fn start_sprint(&self, _: &SprintStart) -> Result<(), PortError> {
        Self::refuse("Jira")
    }

    async fn drop_from_sprint(&self, _: u64, _: &[IssueId]) -> Result<Vec<IssueId>, PortError> {
        Self::refuse("Jira")
    }

    async fn close_sprint(&self, _: &SprintFacts) -> Result<(), PortError> {
        Self::refuse("Jira")
    }
}

#[async_trait]
impl Agents for NotConnected {
    async fn sessions(&self) -> Result<Vec<Session>, PortError> {
        Self::refuse("any agent")
    }
}
