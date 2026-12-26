//! `OpenCode` in a terminal. Versions 1 and 2 have other options and settings.

use serde_json::{Value, json};

use super::{Adapter, Ask, Command, LiveError, Names, copilot};
use crate::ai::{AiError, Program, Version};

const PROGRAM: Program = Program::OpenCode;
/// The first one with `--pure`.
const FIRST_OF_1: Version = Version(1, 3, 4);
/// The oldest one whose options were looked at.
pub(in crate::agent) const FIRST_OF_2: Version = Version(2, 2, 6);

/// The providers that `OpenCode` knows by itself, and the servers behind them.
/// Those with an address in the user's settings are not in here. For Copilot,
/// `api.github.com` is left out: an agent could write to it with any login.
pub(in crate::agent) const PROVIDERS: [(&str, &[&str]); 5] = [
    ("anthropic", &["api.anthropic.com"]),
    ("github-copilot", &copilot::MODELS),
    ("openai", &["api.openai.com"]),
    ("opencode", &["opencode.ai"]),
    ("openrouter", &["openrouter.ai"]),
];

/// It never asks whether to trust a folder, so it doesn't get the settings,
/// plugins and servers of the repo. The list of models is a part of it, so that
/// it needs no other server for it.
pub(in crate::agent) const ALONE: [&str; 5] = [
    "OPENCODE_DISABLE_PROJECT_CONFIG",
    "OPENCODE_DISABLE_CLAUDE_CODE",
    "OPENCODE_DISABLE_AUTOUPDATE",
    "OPENCODE_DISABLE_MODELS_FETCH",
    "OPENCODE_DISABLE_LSP_DOWNLOAD",
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Release {
    One,
    Two,
}

pub(super) struct OpenCode;

impl Adapter for OpenCode {
    fn command(&self, ask: Ask) -> Result<Command, LiveError> {
        let release = release(ask.version)?;
        let model = ask.model.ok_or(AiError::NoModel(PROGRAM))?;
        let provider = match model.split_once('/') {
            Some((provider, name)) if !name.is_empty() => provider,
            _ => return Err(AiError::BadModel(model.into()).into()),
        };
        let hosts = hosts(provider, release)?;
        let mut arguments = match release {
            // A command of an agent could leave a plugin in the home, which would run
            // at the next start.
            Release::One => vec!["--pure".into(), format!("--model={model}")],
            // Otherwise a server that already runs is used, with its settings. The
            // model has no option here, only a setting.
            Release::Two => vec!["--standalone".into()],
        };
        let conversation = ask.conversation;
        match release {
            // Its IDs can't be chosen, but there is only one conversation in the
            // home.
            Release::One if conversation.is_started => arguments.push("--continue".into()),
            Release::One => {}
            // Makes the conversation if there is none with this ID.
            Release::Two => arguments.push(format!("--session=ses_{}", conversation.id.simple())),
        }
        arguments.extend(ask.words.map(|words| format!("--prompt={words}")));
        let settings = match release {
            Release::One => of_version_1(model, provider, &ask.places),
            Release::Two => of_version_2(model, provider, &ask.places),
        };
        let home = ask.places.home;
        let folder = |name| format!("{home}/{name}").into();
        let mut environment = vec![
            ("XDG_CONFIG_HOME", folder("config")),
            ("XDG_DATA_HOME", folder("data")),
            ("XDG_STATE_HOME", folder("state")),
            ("XDG_CACHE_HOME", folder("cache")),
            ("OPENCODE_CONFIG_CONTENT", settings.to_string().into()),
        ];
        environment.extend(ALONE.map(|name| (name, "1".into())));
        Ok(Command {
            arguments,
            environment,
            hosts,
        })
    }
}

fn release(text: &str) -> Result<Release, AiError> {
    let version = Version::find(text);
    let refuse = |advice| AiError::WrongVersion {
        program: PROGRAM,
        version: version.map(|version| version.to_string()),
        advice,
    };
    match version {
        Some(version @ Version(1, ..)) if version >= FIRST_OF_1 => Ok(Release::One),
        Some(version @ Version(2, ..)) if version >= FIRST_OF_2 => Ok(Release::Two),
        Some(Version(1 | 2, ..)) => Err(refuse("Update it and try again.")),
        _ => Err(refuse("cruisectl knows OpenCode 1 and 2.")),
    }
}

fn hosts(provider: &str, release: Release) -> Result<&'static [&'static str], LiveError> {
    if (provider, release) == ("github-copilot", Release::One) {
        // It doesn't know the hosts for each plan.
        return Ok(&copilot::MODELS[..1]);
    }
    let known = PROVIDERS.iter().find(|(name, _)| *name == provider);
    known.map(|(_, hosts)| *hosts).ok_or_else(|| {
        let [names @ .., last] = PROVIDERS.map(|(name, _)| name);
        LiveError::UnknownProvider {
            provider: provider.into(),
            known: format!("{} or {last}", names.join(", ")),
        }
    })
}

/// The rules of the repo, which would be left out with its settings. If there are
/// none, that is no error.
fn rules_of_repo(places: &Names) -> Value {
    json!([format!("{}/AGENTS.md", places.folder)])
}

fn of_version_1(model: &str, provider: &str, places: &Names) -> Value {
    // Has the login. A command of the agent can still read it.
    let login = "*/opencode/auth.json";
    json!({
        "share": "disabled",
        "autoupdate": false,
        "model": model,
        // Otherwise it could take a model of another company for small things.
        "enabled_providers": [provider],
        "instructions": rules_of_repo(places),
        // The last rule that fits counts. So all that isn't named here is asked for,
        // also what a later version adds.
        "permission": {
            "*": "ask",
            "edit": { "*": "ask", login: "deny" },
            "external_directory": { "*": "ask", format!("{}/*", places.temp): "allow" },
            "glob": "allow",
            "grep": "allow",
            "list": "allow",
            "question": "allow",
            "read": { "*": "allow", "*.env": "ask", "*.env.*": "ask", login: "deny" },
            "todowrite": "allow",
        },
        // OpenCode refuses these two agents any change, but the rules above come
        // after its own ones. A plain "deny" still counts after the user said
        // "always" to another agent. The one for `general` doesn't.
        "agent": {
            "explore": { "permission": { "edit": "deny", "task": "deny" } },
            "plan": { "permission": { "edit": "deny", "task": { "general": "deny" } } },
        },
    })
}

/// One mistake in here, and `OpenCode` would ignore all of it.
fn of_version_2(model: &str, provider: &str, places: &Names) -> Value {
    // Has the login, in one of its files. A command of the agent can still read it.
    let login = "*/opencode/opencode*.db*";
    let rule = |action, resource: &str, effect| json!({ "action": action, "resource": resource, "effect": effect });
    json!({
        "share": "disabled",
        "update": "disable",
        "model": model,
        "instructions": rules_of_repo(places),
        "policies": [
            // Without the model, it would take one of another provider.
            rule("provider.use", "*", "deny"),
            rule("provider.use", provider, "allow"),
            rule("mcp.use", "*", "deny"),
            rule("plugin.use", "*", "deny"),
        ],
        // The same as for version 1.
        "permissions": [
            rule("*", "*", "ask"),
            rule("read", "*", "allow"),
            rule("read", "*.env", "ask"),
            rule("read", "*.env.*", "ask"),
            rule("glob", "*", "allow"),
            rule("grep", "*", "allow"),
            rule("question", "*", "allow"),
            rule("external_directory", &format!("{}/*", places.temp), "allow"),
            rule("read", login, "deny"),
            rule("edit", login, "deny"),
        ],
        "agents": {
            "explore": { "permissions": [
                rule("edit", "*", "deny"),
                rule("subagent", "*", "deny"),
            ]},
            "plan": { "permissions": [
                rule("edit", "*", "deny"),
                rule("subagent", "general", "deny"),
            ]},
        },
    })
}
