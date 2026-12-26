//! What the user sees and decides before an agent starts for a story: in a terminal with
//! them, or by itself.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::StoryKey;

/// How to start an agent for a story. Nothing is sent to an agent by looking.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentOffer {
    pub story: StoryKey,
    pub title: String,
    /// Those for the project of the story come first.
    pub repos: Vec<AgentRepo>,
    /// The first words, which the user can change.
    pub instructions: String,
    /// All that the agent gets after them: our rules, and the story from Jira.
    pub task: String,
    /// `None` if no story can be handed over to an agent that works by itself.
    pub by_itself: Option<ByItself>,
}

/// How far an agent goes with a story by itself before it asks the user.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ByItself {
    pub hours: u32,
    pub dollars: u32,
}

/// A repo of the settings in which the agent could work.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentRepo {
    /// With its owner, such as `shop/pay`.
    pub name: String,
    /// The branch for the story, or why there can't be one.
    pub branch: Result<String, String>,
    /// Those that the settings name for it. It can be none.
    pub agents: Vec<AgentKind>,
    /// Whether the settings name a command for its tests.
    pub has_tests: bool,
}

/// An AI program that the settings name for a repo.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentKind {
    /// As in the settings, such as `claude`.
    pub id: String,
    /// For the user, such as `Claude Code`.
    pub name: String,
    /// Without one, the program uses its own default.
    pub model: Option<String>,
    /// Why it can't start there in a terminal.
    pub why_not: Option<String>,
    /// How it works there by itself, or why it can't.
    pub by_itself: Result<Alone, String>,
}

/// How an agent builds a story by itself.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Alone {
    /// If the settings name one.
    pub model: Option<String>,
    pub reviewer: Reviewer,
}

/// The agent that reviews what one by itself has built. It sees the code too.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reviewer {
    /// As in the settings. It can be the same program.
    pub id: String,
    /// For the user.
    pub name: String,
    pub model: Option<String>,
}

/// What the user has agreed to. If anything of it isn't so any more, nothing starts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentStart {
    pub story: StoryKey,
    pub repo: String,
    pub agent: String,
    pub model: Option<String>,
    pub branch: String,
    pub instructions: String,
    /// As in the [`AgentOffer`] that they saw.
    pub task: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AgentRequest {
    Look(StoryKey),
    Start(Box<AgentStart>),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AgentAnswer {
    Offer(Box<AgentOffer>),
    /// Nothing has started, since the user saw something else. This is how it is now.
    Changed(Box<AgentOffer>),
    /// The ID of its session.
    Started(Uuid),
    /// Nothing has started, because the user has to log in for agents first.
    NeedsLogin {
        why: String,
        /// To be run in a terminal.
        command: String,
        /// What else the user should know, such as what is new about the folder.
        notes: Vec<String>,
    },
    /// Nothing has started. For the user.
    Failed(String),
}

impl AgentOffer {
    pub fn repo(&self, name: &str) -> Option<&AgentRepo> {
        self.repos.iter().find(|repo| repo.name == name)
    }

    /// Whether this is still what the user agreed to.
    pub fn is_as_seen(&self, start: &AgentStart) -> bool {
        let repo = self.repo(&start.repo);
        let agent = repo.and_then(|repo| repo.agent(&start.agent));
        self.story == start.story
            && self.task == start.task
            && repo.is_some_and(|repo| repo.branch.as_ref() == Ok(&start.branch))
            && agent.is_some_and(|agent| agent.model == start.model)
    }
}

impl AgentRepo {
    pub fn agent(&self, id: &str) -> Option<&AgentKind> {
        self.agents.iter().find(|agent| agent.id == id)
    }

    /// Why no agent can start there at all.
    pub fn why_not(&self) -> Option<&str> {
        match (&self.branch, &self.agents[..]) {
            (Err(why), _) => Some(why),
            (Ok(_), []) => Some("Your settings allow no agent there. Add one to \"agents\"."),
            (Ok(_), agents) => {
                let all_fail = agents.iter().all(|agent| agent.why_not.is_some());
                all_fail.then(|| agents[0].why_not.as_deref())?
            }
        }
    }
}
