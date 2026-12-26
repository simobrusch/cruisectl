//! What a company may say about Claude Code without allowing an agent more than we do.
//!
//! Its hooks run in each session, also with `--safe-mode`, and its rules for tools count
//! together with ours. What it sets on its own server comes with the login and isn't in
//! these files, so nobody can look at that here.

use serde_json::{Map, Value};

use crate::agent::company::{Company, Stop};

pub(in crate::agent) const COMPANY: Company = Company {
    folder: "claude-code",
    files: &["managed-settings.json"],
    more_files: Some("managed-settings.d"),
    // Only words for the agent.
    harmless_files: &["CLAUDE.md"],
    // Claude Code then refuses our `--strict-mcp-config` and ends at once, also if the
    // file names no server.
    unfit_files: &["managed-mcp.json"],
    placeholders: &[],
    stop: |key, value| stop("", key, value),
};

/// These hold more settings.
const GROUPS: [&str; 4] = [
    "permissions",
    "sandbox",
    "sandbox.filesystem",
    "sandbox.network",
];

/// They only forbid, but too much for us. With the first, Claude Code ignores our
/// `--allowedTools`, so a step can do nothing, and older versions soon forget our
/// `--disallowedTools` as well. With the other, it is unclear whether an agent in a
/// terminal can still read its task, which lies outside of the work folder.
const UNFIT: [&str; 2] = [
    "allowManagedPermissionRulesOnly",
    "permissions.blockReadsOutsideWorkingDirectories",
];

fn stop(group: &str, key: &str, value: &Value) -> Option<Stop> {
    let name = format!("{group}{key}");
    // Only our own names of settings in a group have a dot.
    if key.contains('.') {
        return Some(Stop::More(name));
    }
    // Its own sandbox needs what ours forbids, so it can't start any command, or Claude Code
    // ends at once. This counts more than what else is set for it.
    if name == "sandbox" && value.get("enabled").is_some_and(|on| on != false) {
        return Some(Stop::Unfit("sandbox.enabled".into()));
    }
    if let Value::Object(settings) = value
        && GROUPS.contains(&&*name)
    {
        let group = format!("{name}.");
        let mut settings = settings.iter();
        return settings.find_map(|(key, value)| stop(&group, key, value));
    }
    if is_harmless(&name, value) {
        None
    } else if UNFIT.contains(&&*name) {
        Some(Stop::Unfit(name))
    } else {
        Some(Stop::More(name))
    }
}

/// Whether this setting allows and starts nothing that ours don't. Most of them only
/// forbid more.
fn is_harmless(name: &str, value: &Value) -> bool {
    let is_empty = || {
        value.as_array().is_some_and(Vec::is_empty) || value.as_object().is_some_and(Map::is_empty)
    };
    match name {
        // Only words.
        "$schema" | "attribution" | "claudeMd" | "companyAnnouncements" | "includeCoAuthoredBy"
        // Who may log in, which version may run, and which models, services, servers, shops
        // for plugins and addresses are left.
        | "allowedHttpHookUrls"
        | "allowedMcpServers"
        | "allowedProviders"
        | "autoUpdatesChannel"
        | "availableModels"
        | "availableModelsMatch"
        | "blockedMarketplaces"
        | "deniedMcpServers"
        | "deniedModels"
        | "disabledMcpjsonServers"
        | "forceLoginMethod"
        | "forceLoginOrgUUID"
        | "httpHookAllowedEnvVars"
        | "maxEffortLevel"
        | "minimumVersion"
        | "requiredMaximumVersion"
        | "requiredMinimumVersion"
        | "sshHostAllowlist"
        | "strictKnownMarketplaces"
        | "strictPluginOnlyCustomization"
        // What we forbid stays forbidden if a company asks for it. A rule with a `!` only
        // takes something out of the company's own rules.
        | "permissions.ask"
        | "permissions.deny"
        // They change nothing while its sandbox is off.
        | "sandbox.excludedCommands"
        | "sandbox.filesystem.allowRead"
        | "sandbox.filesystem.allowWrite"
        | "sandbox.filesystem.denyRead"
        | "sandbox.filesystem.denyWrite"
        | "sandbox.network.allowedDomains"
        | "sandbox.network.deniedDomains" => true,
        "env" | "hooks" | "permissions.additionalDirectories" | "permissions.allow" => is_empty(),
        "allowManagedHooksOnly"
        | "allowManagedMcpServersOnly"
        | "disableAgentView"
        | "disableAllHooks"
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
        | "forceRemoteSettingsRefresh"
        | "isolatePeerMachines"
        | "permissions.blockWritesOutsideWorkingDirectories"
        | "permissions.denyInsteadOfPrompting"
        | "sandbox.filesystem.allowManagedReadPathsOnly"
        | "sandbox.network.allowManagedDomainsOnly"
        | "sandbox.network.strictAllowlist" => value == true,
        "allowAllClaudeAiMcps"
        | "allowClaudeInChromeWithManagedMcp"
        | "allowManagedPermissionRulesOnly"
        | "channelsEnabled"
        | "enableAllProjectMcpServers"
        | "enableArtifact"
        | "enableWorkflows"
        | "permissions.blockReadsOutsideWorkingDirectories"
        | "remoteControlAtStartup"
        | "sandbox.allowAppleEvents"
        | "sandbox.allowNestedUserNamespaces"
        | "sandbox.allowNewRepositories"
        | "sandbox.allowUnsandboxedCommands"
        | "sandbox.autoAllowBashIfSandboxed"
        | "sandbox.enabled"
        | "sandbox.enableWeakerNestedSandbox"
        | "sandbox.enableWeakerNetworkIsolation"
        | "sandbox.filesystem.disabled"
        | "sandbox.network.allowAllUnixSockets"
        | "sandbox.network.allowLocalBinding"
        | "syncClaudeAiPlugins"
        | "syncClaudeAiSkills"
        | "useAutoModeDuringPlan" => value == false,
        "sandbox.failIfUnavailable" => value.is_boolean(),
        "disableAutoMode"
        | "disableDeepLinkRegistration"
        | "permissions.disableAutoMode"
        | "permissions.disableBypassPermissionsMode" => value == "disable",
        "crossSessionInbound" => value == "hold" || value == "refuse",
        // We name the mode ourselves, and that counts more. These ask at least as much.
        "permissions.defaultMode" => {
            ["default", "manual", "plan", "dontAsk"].iter().any(|mode| value == mode)
        }
        _ => false,
    }
}
