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
        // Who may log in, which version may run, and which models, servers, shops for
        // plugins and addresses are left.
        "$schema"
        | "claudeMd"
        | "forceLoginMethod"
        | "forceLoginOrgUUID"
        | "allowedProviders"
        | "requiredMinimumVersion"
        | "requiredMaximumVersion"
        | "availableModels"
        | "availableModelsMatch"
        | "deniedModels"
        | "maxEffortLevel"
        | "allowedMcpServers"
        | "deniedMcpServers"
        | "disabledMcpjsonServers"
        | "strictKnownMarketplaces"
        | "blockedMarketplaces"
        | "strictPluginOnlyCustomization"
        | "allowedHttpHookUrls"
        | "httpHookAllowedEnvVars"
        | "sshHostAllowlist" => true,
        "disableAllHooks"
        | "allowManagedHooksOnly"
        | "allowManagedMcpServersOnly"
        | "allowManagedPermissionRulesOnly"
        | "disableAgentView"
        | "disableArtifact"
        | "disableBrowserExternalNavigation"
        | "disableBundledSkills"
        | "disableClaudeAiConnectors"
        | "disableCommandPluginSources"
        | "disableDesktopLocalSessions"
        | "disableDirectMcpSkills"
        | "disableMobileSimulatorTools"
        | "disableRemoteControl"
        | "disableRemotePreviewScripts"
        | "disableSideloadFlags"
        | "disableSkillShellExecution"
        | "disableWorkflows"
        | "enforceAnthropicSignIn"
        | "enforceAvailableModels"
        | "fastModePerSessionOptIn"
        | "isolatePeerMachines" => value == true,
        "allowAllClaudeAiMcps"
        | "allowClaudeInChromeWithManagedMcp"
        | "channelsEnabled"
        | "enableAllProjectMcpServers"
        | "enableArtifact"
        | "enableWorkflows"
        | "remoteControlAtStartup"
        | "syncClaudeAiPlugins"
        | "syncClaudeAiSkills"
        | "useAutoModeDuringPlan" => value == false,
        "disableAutoMode" | "disableDeepLinkRegistration" => value == "disable",
        "crossSessionInbound" => value == "hold" || value == "refuse",
        "permissions" => all(value, is_stricter),
        "sandbox" => only_locks_in(value),
        _ => false,
    }
}

fn all(settings: &Value, fits: fn(&str, &Value) -> bool) -> bool {
    let settings = settings.as_object();
    settings.is_some_and(|settings| settings.iter().all(|(key, value)| fits(key, value)))
}

/// What we forbid stays forbidden if a company asks for it. A rule with a `!` only takes
/// something out of the company's own rules.
fn is_stricter(key: &str, value: &Value) -> bool {
    match key {
        "deny" | "ask" => true,
        "allow" => value.as_array().is_some_and(Vec::is_empty),
        // We name the mode ourselves, and that counts more. These ask at least as much.
        "defaultMode" => ["default", "manual", "plan", "dontAsk"]
            .iter()
            .any(|mode| value == mode),
        "disableBypassPermissionsMode" | "disableAutoMode" => value == "disable",
        "blockReadsOutsideWorkingDirectories"
        | "blockWritesOutsideWorkingDirectories"
        | "denyInsteadOfPrompting" => value == true,
        _ => false,
    }
}

/// Its own sandbox around commands is one more lock, unless they then run without a
/// question. Older versions do that if nobody forbids it.
fn only_locks_in(sandbox: &Value) -> bool {
    let is_on = sandbox.get("enabled").is_some_and(|on| on != false);
    (!is_on || sandbox["autoAllowBashIfSandboxed"] == false)
        && all(sandbox, |key, value| match key {
            "enabled" | "failIfUnavailable" => value.is_boolean(),
            "allowUnsandboxedCommands" | "autoAllowBashIfSandboxed" => value == false,
            // What isn't in the sandbox needs the same questions as without one.
            "excludedCommands" => true,
            "filesystem" => all(value, |key, value| match key {
                "allowRead" | "allowWrite" | "denyRead" | "denyWrite" => true,
                "allowManagedReadPathsOnly" => value == true,
                _ => false,
            }),
            "network" => all(value, |key, value| match key {
                "allowedDomains" | "deniedDomains" => true,
                "allowManagedDomainsOnly" | "strictAllowlist" => value == true,
                _ => false,
            }),
            _ => false,
        })
}
