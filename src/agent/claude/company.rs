//! What a company may say about Claude Code without allowing an agent more than we do.
//!
//! Its hooks run in each session, also with `--safe-mode`, and its rules for tools count
//! together with ours. What it sets on its own server comes with the login and isn't in
//! these files, so nobody can look at that here.

use serde_json::Value;

use crate::agent::company::Company;

/// With a `managed-mcp.json`, Claude Code refuses our `--strict-mcp-config` and ends at
/// once. So that isn't harmless either.
pub(in crate::agent) const COMPANY: Company = Company {
    folder: "claude-code",
    files: &["managed-settings.json"],
    more_files: Some("managed-settings.d"),
    // Only words for the agent.
    harmless_files: &["CLAUDE.md"],
    placeholders: &[],
    is_harmless,
};

fn is_harmless(key: &str, value: &Value) -> bool {
    match key {
        // Who may log in, and which models, servers and shops for plugins are left.
        "$schema"
        | "claudeMd"
        | "forceLoginMethod"
        | "forceLoginOrgUUID"
        | "availableModels"
        | "allowedMcpServers"
        | "deniedMcpServers"
        | "strictKnownMarketplaces"
        | "blockedMarketplaces" => true,
        "disableAllHooks" | "allowManagedHooksOnly" | "allowManagedMcpServersOnly" => value == true,
        "disableAutoMode" => value == "disable",
        "permissions" => value
            .as_object()
            .is_some_and(|rules| rules.iter().all(|(key, value)| is_stricter(key, value))),
        _ => false,
    }
}

/// What we forbid stays forbidden if a company asks for it.
fn is_stricter(key: &str, value: &Value) -> bool {
    match key {
        "deny" | "ask" => true,
        "allow" => value.as_array().is_some_and(Vec::is_empty),
        "defaultMode" => value == "default",
        "disableBypassPermissionsMode" | "disableAutoMode" => value == "disable",
        _ => false,
    }
}
