//! The services that an agent can use through `OpenCode`.

use super::NAME;
use crate::agent::words::identifier;

/// Those that take a key and whose servers are known. One with an address in the user's
/// settings isn't in here, nor one with an account: nobody knows what else its login may
/// do.
const SERVICES: [Service; 4] = [
    Service::new("anthropic", &["api.anthropic.com"]),
    Service::new("openai", &["api.openai.com"]),
    Service::new("opencode", &["opencode.ai"]),
    Service::new("openrouter", &["openrouter.ai"]),
];
/// In bytes, for the name of a service.
const MOST_NAME: usize = 24;

/// Who runs the model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::agent) struct Service {
    pub name: &'static str,
    pub hosts: &'static [&'static str],
}

impl Service {
    const fn new(name: &'static str, hosts: &'static [&'static str]) -> Self {
        Self { name, hosts }
    }

    /// The one of this model. The reason has the form of the one in
    /// [`StepEnd::Failed`](crate::domain::work::StepEnd::Failed).
    pub fn of(model: &str) -> Result<Self, String> {
        let provider = match model.split_once('/') {
            Some((provider, name)) if !name.is_empty() => provider,
            _ => {
                let why = "The model in the settings has no service before it, as in openai/gpt-5";
                return Err(why.into());
            }
        };
        let mut known = SERVICES.into_iter();
        if let Some(service) = known.find(|service| service.name == provider) {
            return Ok(service);
        }
        let provider = identifier(provider, MOST_NAME);
        Err(format!(
            "{NAME} can't use {provider} for agents, only {}",
            SERVICES.map(|service| service.name).join(", ")
        ))
    }
}
