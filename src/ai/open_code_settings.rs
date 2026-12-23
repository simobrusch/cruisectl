//! Our settings for `OpenCode`: one agent of ours, and nothing that it could use.

use serde_json::{Map, Value, json};

use super::prompt::RULES;

/// An agent of ours, so that no agent of the user is used.
pub(super) const AGENT: &str = "cruisectl";

/// `servers` are all that the user has set up, to be switched off.
pub(super) fn of_version_1(model: &str, provider: &str, servers: &[String]) -> Value {
    let off = |name: &String| (name.clone(), json!({ "enabled": false }));
    json!({
        "share": "disabled",
        // If it is missing, that is an error, and no other agent is used.
        "default_agent": AGENT,
        "autoupdate": false,
        "snapshot": false,
        "model": model,
        "small_model": model,
        "enabled_providers": [provider],
        "permission": { "*": "deny" },
        "agent": { AGENT: {
            "mode": "primary",
            "prompt": RULES,
            "permission": { "*": "deny" },
        }},
        "mcp": servers.iter().map(off).collect::<Map<_, _>>(),
    })
}

/// One mistake in here, and `OpenCode` would ignore all of it.
pub(super) fn of_version_2(provider: &str) -> Value {
    let rule = |action, resource: &str, effect| json!({ "action": action, "resource": resource, "effect": effect });
    let nothing = json!([rule("*", "*", "deny")]);
    json!({
        "share": "disabled",
        "default_agent": AGENT,
        "update": "disable",
        "snapshots": false,
        "policies": [
            rule("provider.use", "*", "deny"),
            rule("provider.use", provider, "allow"),
            rule("tool.use", "*", "deny"),
            rule("mcp.use", "*", "deny"),
            rule("skill.use", "*", "deny"),
            rule("plugin.use", "*", "deny"),
            rule("websearch.use", "*", "deny"),
        ],
        "permissions": nothing,
        "agents": { AGENT: { "mode": "primary", "system": RULES, "permissions": nothing }},
    })
}
