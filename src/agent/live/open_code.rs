//! `OpenCode` 2 in a terminal, with a key of the user for one service. Its version is
//! checked before it gets a home.

use std::path::Path;

use serde_json::{Value, json};

use super::{Adapter, Ask, Command, LiveError, Names};
use crate::agent::opencode::{KEY, Service, environment, key_from, session_of};
use crate::ai::Program;

pub(super) struct OpenCode;

impl Adapter for OpenCode {
    fn command(&self, ask: Ask) -> Result<Command, LiveError> {
        let model = ask.model.ok_or(LiveError::NoModel(Program::OpenCode))?;
        let service = Service::of(model).map_err(LiveError::Model)?;
        let mut arguments = vec![
            // Otherwise a server that already runs is used, with its settings. The model
            // has no option here, only a setting.
            "--standalone".into(),
            // Goes on with it, or begins it under this ID.
            format!("--session={}", session_of(ask.conversation)),
        ];
        arguments.extend(ask.words.map(|words| format!("--prompt={words}")));
        let settings = settings(model, service, &ask.places);
        let mut environment = environment(Path::new(&ask.places.home), &settings);
        // The user could switch the questions off in the window, and by accident.
        let window = json!({ "session": { "permissions": "prompt" } });
        environment.push(("OPENCODE_CLI_CONFIG_CONTENT", window.to_string().into()));
        Ok(Command {
            arguments,
            environment,
            hosts: service.hosts,
        })
    }
}

/// A rule with a mistake is left out without a word, and then `OpenCode` asks for
/// nothing. So it is asked before each start whether it has them all.
fn settings(model: &str, service: Service, places: &Names) -> Value {
    let Names { folder, home, temp } = places;
    let rule = |action, resource: &str, effect| json!({ "action": action, "resource": resource, "effect": effect });
    // A command of the agent can still read it.
    let key = format!("{home}/{KEY}");
    json!({
        "share": "disabled",
        "update": "disable",
        // They run commands without a question, later or after each change.
        "automations": false,
        "formatter": false,
        "lsp": false,
        "model": model,
        // The rules of the repo, which are left out with its settings. If there are none,
        // that is no error.
        "instructions": [format!("{folder}/AGENTS.md")],
        "policies": [
            // Without the model, it would take one of another provider.
            rule("provider.use", "*", "deny"),
            rule("provider.use", service.name, "allow"),
            rule("mcp.use", "*", "deny"),
            rule("plugin.use", "*", "deny"),
            rule("skill.use", "*", "deny"),
            rule("websearch.use", "*", "deny"),
        ],
        "providers": { service.name: { "settings": key_from(Path::new(home)) } },
        // The last one that fits counts. So all that isn't named here is asked for, also
        // what a later version adds.
        "permissions": [
            rule("*", "*", "ask"),
            rule("read", "*", "allow"),
            rule("read", "*.env", "ask"),
            rule("read", "*.env.*", "ask"),
            rule("glob", "*", "allow"),
            rule("grep", "*", "allow"),
            rule("question", "*", "allow"),
            rule("external_directory", &format!("{temp}/*"), "allow"),
            // The whole of what a tool gave, if it was too long for the model.
            rule("external_directory", &format!("{home}/data/opencode/tool-output/*"), "allow"),
            // A program that the agent writes. Some of what it can do asks for nothing, such
            // as a new worktree with the commands of the repo for it.
            rule("execute", "*", "deny"),
            rule("read", &key, "deny"),
            rule("edit", &key, "deny"),
        ],
        // OpenCode refuses these two agents any change, but the rules above come after its
        // own ones. A plain "deny" still counts after the user said "always" to another
        // agent. The one for `general` doesn't.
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
