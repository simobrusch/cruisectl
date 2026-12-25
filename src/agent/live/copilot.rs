//! GitHub Copilot CLI in a terminal.

use super::{Adapter, Ask, Command, LiveError};
use crate::ai::{AiError, Program, Version};

/// The oldest one whose options were looked at.
const FIRST: Version = Version(1, 0, 116);

/// Where it checks the login, and its service. Which one of the last three it
/// uses depends on the plan of the user, which we don't know.
pub(super) const HOSTS: [&str; 5] = [
    "api.github.com",
    "api.githubcopilot.com",
    "api.individual.githubcopilot.com",
    "api.business.githubcopilot.com",
    "api.enterprise.githubcopilot.com",
];

const ALWAYS: [&str; 3] = [
    "--no-auto-update",
    // Otherwise it would load conversations from other computers.
    "--sync-session=off",
    "--disable-builtin-mcps",
];

pub(super) struct Copilot;

impl Adapter for Copilot {
    /// It reads its temp folder without a question, so the task needs no rule.
    fn command(&self, ask: Ask) -> Result<Command, LiveError> {
        let version = Version::find(ask.version);
        if version.is_none_or(|version| version < FIRST) {
            return Err(LiveError::Choice(AiError::WrongVersion {
                program: Program::Copilot,
                version: version.map(|version| version.to_string()),
                advice: "Update it and try again.",
            }));
        }
        let home = ask.places.home;
        let mut arguments: Vec<String> = ALWAYS.map(String::from).into();
        // Has the login if there is no keyring. A command of the agent can still
        // read it.
        arguments.extend(
            ["read", "write"].map(|tool| format!("--deny-tool={tool}({home}/config.json)")),
        );
        arguments.extend(ask.model.map(|model| format!("--model={model}")));
        let id = ask.conversation.id;
        arguments.push(if ask.conversation.is_started {
            format!("--resume={id}")
        } else {
            format!("--session-id={id}")
        });
        arguments.extend(ask.words.map(|words| format!("--interactive={words}")));
        Ok(Command {
            arguments,
            environment: vec![
                ("COPILOT_HOME", home.into()),
                ("COPILOT_CACHE_HOME", format!("{home}/cache").into()),
                // The option leaves the updates of plugins on.
                ("COPILOT_AUTO_UPDATE", "false".into()),
            ],
            hosts: &HOSTS,
        })
    }
}
