//! Finds out if the user has sent a program to another service than its own.
//! Then a text could end up where nobody expects it, so the user has to agree.

use std::fmt;

use serde_json::Value;

use super::address::{has_template, shown};
use super::{AiError, Choice, Environment, Program};

/// Another service, and where it is set. The user agrees to exactly this one:
/// with another address, it is another service.
#[derive(Clone, PartialEq, Eq)]
pub struct Service {
    /// A variable, or a place in the program's own settings.
    pub setting: String,
    /// Without a name or a password that may be in it. `None` for a switch.
    pub address: Option<String>,
}

/// The address is from the user's environment, so it is in no log.
impl fmt::Debug for Service {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Service({})", self.setting)
    }
}

/// Each of these sends Claude Code to another service.
const CLAUDE: [&str; 9] = [
    "ANTHROPIC_BASE_URL",
    "ANTHROPIC_UNIX_SOCKET",
    "CLAUDE_CODE_USE_ANTHROPIC_AWS",
    "CLAUDE_CODE_USE_ANTHROPIC_GOOGLE_CLOUD",
    "CLAUDE_CODE_USE_BEDROCK",
    "CLAUDE_CODE_USE_FOUNDRY",
    "CLAUDE_CODE_USE_GATEWAY",
    "CLAUDE_CODE_USE_MANTLE",
    "CLAUDE_CODE_USE_VERTEX",
];
/// These only count together with one of the switches above.
const CLAUDE_ADDRESSES: [&str; 6] = [
    "ANTHROPIC_AWS_BASE_URL",
    "ANTHROPIC_BEDROCK_BASE_URL",
    "ANTHROPIC_BEDROCK_MANTLE_BASE_URL",
    "ANTHROPIC_FOUNDRY_BASE_URL",
    "ANTHROPIC_GOOGLE_CLOUD_BASE_URL",
    "ANTHROPIC_VERTEX_BASE_URL",
];
const COPILOT: [&str; 3] = [
    "COPILOT_PROVIDER_BASE_URL",
    // Another GitHub than the public one.
    "COPILOT_GH_HOST",
    "GH_HOST",
];

/// What debug output of `OpenCode` has in the place of a secret, or of an address
/// with a login in it.
const HIDDEN: &str = "***";

/// The services that the variables of the user name for this program, also those
/// that the user wants to pass on.
pub(super) fn in_environment(
    environment: &Environment,
    choice: &Choice,
) -> Result<Vec<Service>, AiError> {
    let program = choice.program;
    if let Some(setting) = choice.variables.iter().find(|name| {
        let value = environment.get(name).unwrap_or_default();
        is_name_variable(name) && !is_plain_name(&value.to_string_lossy())
    }) {
        let setting = setting.clone();
        return Err(AiError::UnclearAddress { program, setting });
    }
    let mut names = known(environment, choice);
    let is_new = |name: &&String| !names.contains(name) && names_address(environment, name);
    let more: Vec<_> = choice.variables.iter().filter(is_new).cloned().collect();
    names.extend(more);
    let services = names.into_iter().filter_map(|setting| {
        let value = environment.get(&setting)?.to_string_lossy();
        let is_public = program == Program::Copilot && value == "github.com";
        let address = match value.trim() {
            _ if is_public => return None,
            value if !is_on(value) => return None,
            value if is_switch(value) => None,
            value => match shown(value) {
                Some(address) => Some(address),
                None => return Some(Err(AiError::UnclearAddress { program, setting })),
            },
        };
        Some(Ok(Service { setting, address }))
    });
    services.collect()
}

/// The variables that send this program somewhere else.
fn known(environment: &Environment, choice: &Choice) -> Vec<String> {
    let is_set = |name: &&str| {
        let value = environment.get(name).unwrap_or_default();
        is_on(&value.to_string_lossy())
    };
    let names = match choice.program {
        Program::Claude => {
            let mut found: Vec<_> = CLAUDE.into_iter().filter(is_set).collect();
            if found.iter().any(|name| name.contains("_USE_")) {
                found.extend(CLAUDE_ADDRESSES);
            }
            found
        }
        Program::Copilot => COPILOT.to_vec(),
        Program::OpenCode => {
            let model = choice.model.as_deref().unwrap_or_default();
            let provider = model.split('/').next().unwrap_or_default();
            let name = provider.to_uppercase().replace(['-', '.'], "_");
            return vec![format!("{name}_BASE_URL")];
        }
    };
    names.into_iter().map(String::from).collect()
}

fn names_address(environment: &Environment, name: &str) -> bool {
    let value = environment.get(name).unwrap_or_default().to_string_lossy();
    let ends = ["_BASE", "_ENDPOINT", "_HOST", "_URI", "_URL"];
    let name = name.to_uppercase();
    value.contains("://") || ends.iter().any(|end| name.ends_with(end))
}

/// The names under which Claude Code's settings name another service. Nothing
/// else of them is kept.
pub(super) fn in_claude_settings(settings: &Value) -> Vec<&'static str> {
    let is_set = |name: &&str| settings["env"].get(name).is_some();
    CLAUDE.into_iter().filter(is_set).collect()
}

/// All addresses in these settings, which are at `place`. Fails if one of them
/// isn't clear, since the user can't agree to a part.
pub(super) fn in_settings(
    program: Program,
    place: &str,
    settings: &Value,
) -> Result<Vec<Service>, AiError> {
    let mut found = Vec::new();
    collect("", settings, &mut found).ok_or_else(|| AiError::UnclearAddress {
        program,
        setting: place.into(),
    })?;
    found.sort();
    found.dedup();
    let services = found.into_iter().map(|address| Service {
        setting: place.into(),
        address: Some(address),
    });
    Ok(services.collect())
}

/// `None` if something isn't clear.
fn collect(key: &str, settings: &Value, found: &mut Vec<String>) -> Option<()> {
    match settings {
        Value::Object(fields) => {
            // There, any name is that of a model.
            let are_models = key.eq_ignore_ascii_case("models");
            fields.iter().try_for_each(|(key, value)| {
                // A name could turn into that of an address.
                (!has_template(key)).then_some(())?;
                if !are_models && are_headers(key, value) {
                    return Some(());
                }
                collect(key, value, found)
            })
        }
        Value::Array(items) => items.iter().try_for_each(|item| collect(key, item, found)),
        Value::String(text) if text == HIDDEN => is_secret(key).then_some(()),
        Value::String(text) if is_name(key) => is_plain_name(text).then_some(()),
        Value::String(text) if is_address(key, text) => {
            found.push(shown(text)?);
            Some(())
        }
        // Without an end, it would swallow the settings after it.
        Value::String(text) => (!is_open(text)).then_some(()),
        _ => Some(()),
    }
}

/// They go to the service, and don't say where it is.
fn are_headers(key: &str, value: &Value) -> bool {
    let is_text = |(name, value): (&String, &Value)| !has_template(name) && value.is_string();
    let fields = value.as_object();
    key.eq_ignore_ascii_case("headers") && fields.is_some_and(|all| all.iter().all(is_text))
}

/// Whether this value names an account or a place, which becomes a part of the
/// address, such as `https://NAME.azure.com`.
fn is_name(key: &str) -> bool {
    let key = key.to_lowercase().replace(['_', '-'], "");
    ["account", "accountid", "location", "region", "resourcename"].contains(&key.as_str())
}

/// The same for a variable.
fn is_name_variable(name: &str) -> bool {
    let name = name.to_uppercase();
    let ends = ["ACCOUNT", "ACCOUNT_ID", "LOCATION", "RESOURCE_NAME"];
    name.contains("REGION") || ends.iter().any(|end| name.ends_with(end))
}

/// Whether nothing in it could end the name of a host.
fn is_plain_name(text: &str) -> bool {
    let is_plain = |c: char| c.is_ascii_alphanumeric() || ['-', '_', '.'].contains(&c);
    text.chars().all(is_plain)
}

/// Whether this value decides where a text goes, so that it has to be filled in.
pub(super) fn is_place(key: &str, text: &str) -> bool {
    is_name(key) || is_address(key, text)
}

/// Whether the name of a variable or a file starts here, but doesn't end.
fn is_open(text: &str) -> bool {
    let is_open = |start| text.split(start).skip(1).any(|rest| !rest.contains('}'));
    is_open("{env:") || is_open("{file:")
}

/// Whether this value says where a service is. Any text could, if it looks like
/// an address.
fn is_address(key: &str, text: &str) -> bool {
    let key = key.to_lowercase();
    let start = text.trim_start().to_lowercase();
    let is_full = ["http:", "https:", "//"]
        .iter()
        .any(|one| start.starts_with(one));
    let is_name = ["api", "endpoint", "host", "hostname"].contains(&key.as_str());
    // Such as `/v1/models`, which is a part of the main address.
    let is_path = start.starts_with('/') && !start.starts_with(r"/\") && key != "baseurl";
    let has_name = (is_name || key.ends_with("url") || key.ends_with("uri")) && !is_path;
    is_full || text.contains("://") || has_name && !text.trim().is_empty()
}

/// Whether `OpenCode` hides every value with this name.
fn is_secret(key: &str) -> bool {
    let key: String = key.to_lowercase().replace(['_', '-', '.', ' '], "");
    let parts = ["apikey", "secret", "password", "credential", "privatekey"];
    let ends = ["token", "authorization", "cookie"];
    parts.iter().any(|part| key.contains(part)) || ends.iter().any(|end| key.ends_with(end))
}

/// Fails with those that the user hasn't agreed to.
pub(super) fn check(found: &[Service], choice: &Choice) -> Result<(), AiError> {
    let missing = found.iter().filter(|one| !choice.services.contains(one));
    let services: Vec<_> = missing.cloned().collect();
    if services.is_empty() {
        return Ok(());
    }
    Err(AiError::OtherService {
        program: choice.program,
        services,
    })
}

fn is_on(value: &str) -> bool {
    let value = value.trim().to_lowercase();
    !["", "0", "false", "no", "off"].contains(&value.as_str())
}

fn is_switch(value: &str) -> bool {
    ["1", "true", "yes", "on"].contains(&value.to_lowercase().as_str())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn addresses(settings: &Value) -> Option<Vec<String>> {
        let mut found = Vec::new();
        collect("", settings, &mut found)?;
        found.sort();
        Some(found)
    }

    fn address(settings: &Value) -> String {
        let is_full = settings.to_string().contains("https");
        if is_full {
            "https://a.example"
        } else {
            "a.example"
        }
        .into()
    }

    #[test]
    fn addresses_are_found_anywhere_in_the_settings_of_a_provider() {
        let settings = json!({
            "name": "Mine",
            "options": { "baseURL": "https://a.example", "apiKey": "***", "modelsURL": "/v1" },
            "models": { "m": { "provider": { "api": "b.example" }, "any": ["https://c.example"] } },
            "Headers": { "Referer": "https://not.a.service", "x": "***" },
        });

        let found = addresses(&settings).expect("clear");

        assert_eq!(
            found,
            ["b.example", "https://a.example", "https://c.example"]
        );
        assert_eq!(addresses(&json!({"models": {}})), Some(Vec::new()));
        // Names of models and nested objects are no headers.
        for settings in [
            json!({"models": {"headers": {"api": "https://a.example"}}}),
            json!({"Models": {"Headers": {"api": "https://a.example"}}}),
            json!({"headers": {"x": {"url": "a.example"}, "y": "z"}}),
        ] {
            assert_eq!(addresses(&settings), Some(vec![address(&settings)]));
        }
        for unclear in [
            json!({"baseURL": "***"}),
            json!({"url": "//a.example"}),
            json!({"any": "https:/a.example"}),
            json!({"headers": {"{env:NAME}": "x"}}),
            json!({"resource_name": "a/b"}),
            json!({"{env:NAME}": "a.example"}),
            json!({"any": "see https://a.example"}),
            json!({"any": "{env:NAME"}),
        ] {
            assert_eq!(addresses(&unclear), None, "{unclear}");
        }
    }

    #[test]
    fn an_address_is_not_in_the_debug_output() {
        let found = in_settings(
            Program::OpenCode,
            "provider.x",
            &json!({"url": "a.example"}),
        );

        assert_eq!(format!("{found:?}"), "Ok([Service(provider.x)])");
    }
}
