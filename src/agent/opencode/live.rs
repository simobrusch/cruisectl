//! Looks whether `OpenCode` asks the user in a terminal, before it starts there.
//!
//! It drops rules that it doesn't understand without a word and keeps the rest of the
//! settings, also the key. By default it asks for nearly nothing. So a version with other
//! rules would do everything at once, and nobody would notice in time.

use serde_json::Value;
use tokio_util::sync::CancellationToken;

use super::Service;
use super::command::{CONVERSATIONS, SETTINGS};
use super::home::DATABASE;
use super::start::OpenStep;
use crate::agent::home::HomeError;
use crate::agent::refusal::Refusal;
use crate::agent::{AgentPlace, Runner};
use crate::domain::work::{Conversation, WorkId};
use crate::pty::AgentHome;

const ASKS_NOTHING: &str = "This OpenCode would not ask you before it changes files or runs \
    commands, so the agent didn't start. If this computer has rules for OpenCode in \
    /etc/opencode, they can be the reason. Otherwise update cruisectl, or choose another AI \
    program.";

impl Runner {
    /// Makes the home for a conversation in a terminal, with the key.
    pub(in crate::agent) async fn open_code_in_terminal(
        &self,
        work: &WorkId,
        place: &AgentPlace,
        conversation: Conversation,
        service: Service,
    ) -> Result<(AgentHome, OpenStep), Refusal> {
        let stop = CancellationToken::new();
        self.check_open_code(place, &stop).await?;
        let opened = self.open_code_home(work, conversation, service.name).await;
        let (home, step) = opened?;
        let step = OpenStep::new(step, home.clone(), conversation);
        Ok((home, step))
    }

    /// Asks the program what it makes of our settings, which are in the variables of its
    /// home. If it goes on with a conversation, that may not change them either.
    pub(in crate::agent) async fn asks_the_user(
        &self,
        step: &mut OpenStep,
        home: &AgentHome,
        place: &AgentPlace,
        conversation: Conversation,
    ) -> Result<(), Refusal> {
        let stop = CancellationToken::new();
        step.asked = home.clone();
        if conversation.is_started {
            self.check_conversation(step, place, &stop).await?;
        }
        let rules = rules(home).ok_or(Refusal::Silent)?;
        let question = ["debug", "agents", "--standalone"];
        let asked = Some(without_conversation(home));
        let agents = self.ask(&question, place, asked, &stop).await?.whole()?;
        match keep(&agents, &rules) {
            Some(true) => Ok(()),
            Some(false) => Err(Refusal::Home(HomeError::Unusable(ASKS_NOTHING.into()))),
            None => Err(Refusal::Silent),
        }
    }
}

/// `OpenCode` makes the file at each start, and then the conversation would seem to have
/// begun.
fn without_conversation(home: &AgentHome) -> AgentHome {
    let mut home = home.clone();
    let other = home.folder.join("cache").join(DATABASE);
    for (name, value) in &mut home.variables {
        if name == CONVERSATIONS {
            *value = other.display().to_string();
        }
    }
    home
}

/// Those that we have set for all agents.
fn rules(home: &AgentHome) -> Option<Vec<Value>> {
    let mut variables = home.variables.iter();
    let (_, settings) = variables.find(|(name, _)| name == SETTINGS)?;
    let mut settings: Value = serde_json::from_str(settings).ok()?;
    let rules = serde_json::from_value::<Vec<Value>>(settings["permissions"].take()).ok()?;
    (!rules.is_empty()).then_some(rules)
}

/// Whether all agents of the program have these rules, and nothing after them allows more:
/// the last one that fits counts. `None` if the answer names no agent.
fn keep(agents: &str, rules: &[Value]) -> Option<bool> {
    let agents: Vec<Value> = serde_json::from_str(agents.trim()).ok()?;
    let keeps = |agent: &Value| {
        let all = agent["permissions"]
            .as_array()
            .map_or(&[][..], Vec::as_slice);
        let at = all.windows(rules.len()).rposition(|part| part == rules);
        let after = at.map(|at| &all[at + rules.len()..]);
        let is_safe = |rule: &Value| rule["effect"] == "ask" || rule["effect"] == "deny";
        after.is_some_and(|after| after.iter().all(is_safe))
    };
    (!agents.is_empty()).then(|| agents.iter().all(keeps))
}
