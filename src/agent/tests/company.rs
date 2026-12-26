//! What a company has set for the programs of agents on this computer.

use std::os::unix::fs::symlink;

use serde_json::{Value, json};

use super::*;
use crate::ai::Program;
use crate::clean::clean;

/// A program that nobody should start.
pub const RAN: &str = "#!/bin/sh\necho ran >>\"$TMPDIR/ran\"; exit 1";

impl Stage {
    /// The company says this in one of its files, which comes back.
    pub fn of_company(&self, program: Program, file: &str, text: &str) -> PathBuf {
        let file = self.runner.company_folder(program).join(file);
        write(&file, text);
        file
    }

    async fn why(&self, program: Program) -> Option<String> {
        self.runner.why_company_stops(program).await
    }

    /// Whether these settings stop agents, and the file and the setting are named.
    async fn is_stopped_by(&self, program: Program, file: &str, key: &str, value: Value) -> bool {
        let settings = json!({"$schema": "x", key: value});
        let file = self.of_company(program, file, &settings.to_string());
        let Some(why) = self.why(program).await else {
            return false;
        };
        let name = format!("{:?} in {} can allow more", clean(key), file.display());
        assert!(why.contains(&name), "{why}");
        assert!(why.contains(program.name()), "{why}");
        true
    }
}

fn rule(action: &str, effect: &str) -> Value {
    json!({"action": action, "resource": "*", "effect": effect})
}

#[test]
fn the_folders_are_those_that_the_programs_read() {
    let runner = Runner::new(Path::new("/data"), Vec::new());
    for (program, folder) in [
        (Program::Claude, "/etc/claude-code"),
        (Program::OpenCode, "/etc/opencode"),
    ] {
        assert_eq!(runner.company_folder(program), Path::new(folder));
    }
}

#[tokio::test]
async fn without_a_company_nothing_stops_an_agent() {
    let stage = Stage::new();
    for program in [Program::Claude, Program::OpenCode] {
        assert_eq!(stage.why(program).await, None);
        fs::create_dir_all(stage.runner.company_folder(program)).expect("create");
        assert_eq!(stage.why(program).await, None);
    }
}

#[tokio::test]
async fn what_can_allow_opencode_more_stops_it() {
    let stage = Stage::new();
    for (key, value) in [
        ("permissions", json!([rule("shell", "allow")])),
        (
            "permissions",
            json!([rule("shell", "deny"), rule("shell", "later")]),
        ),
        ("permissions", json!([rule("*", "ask")])),
        ("permissions", json!([rule("exec?te", "ask")])),
        ("permissions", json!([rule("execute", "ask")])),
        ("permissions", json!([{"effect": "ask"}])),
        ("permissions", json!({"shell": "allow"})),
        ("policies", json!([rule("mcp.use", "allow")])),
        ("policies", json!([rule("mcp.use", "ask")])),
        ("mcp", json!({"servers": {}})),
        ("plugins", json!([])),
        ("share", json!("auto")),
        ("update", json!("auto")),
        ("automations", json!(true)),
        ("formatter", json!({})),
        ("lsp", json!(true)),
        ("snapshots", json!(true)),
        ("warming", json!(true)),
        ("autoupdate", json!("notify")),
        ("permission", json!("allow")),
        ("permission", json!("ask")),
        ("permission", json!({"bash": "allow"})),
        ("permission", json!({"bash": {"*": "deny", "ls": "allow"}})),
        ("permission", json!({"write": "ask"})),
        ("permission", json!({"patch": "ask"})),
        ("permission", json!({"apply_patch": {"*": "ask"}})),
        ("permission", json!({"read": "ask"})),
        ("permission", json!(["deny"])),
        ("tools", json!({"bash": false, "write": true})),
        ("enabled_providers", json!(["openai"])),
        ("model", json!("openai/gpt-5")),
        ("new\u{1b}[31m", json!(1)),
    ] {
        let text = value.to_string();
        for file in ["opencode.jsonc", "opencode.json"] {
            let is_stopped = stage.is_stopped_by(Program::OpenCode, file, key, value.clone());
            assert!(is_stopped.await, "{key} {text}");
            let file = stage.runner.company_folder(Program::OpenCode).join(file);
            fs::remove_file(file).expect("remove");
        }
    }
}

#[tokio::test]
async fn what_only_forbids_opencode_more_does_not_stop_it() {
    let stage = Stage::new();
    for (key, value) in [
        (
            "permissions",
            json!([rule("shell", "deny"), rule("webfetch", "ask")]),
        ),
        ("policies", json!([rule("mcp.use", "deny")])),
        ("share", json!("disabled")),
        ("update", json!("disable")),
        ("automations", json!(false)),
        ("formatter", json!(false)),
        ("lsp", json!(false)),
        ("snapshots", json!(false)),
        ("warming", json!(false)),
        ("disabled_providers", json!(["openai"])),
        ("snapshot", json!(false)),
        ("autoshare", json!(false)),
        ("autoupdate", json!(false)),
        ("permission", json!("deny")),
        (
            "permission",
            json!({"bash": "ask", "write": "deny", "webfetch": {"*": "deny"}}),
        ),
        ("tools", json!({"bash": false})),
    ] {
        let is_stopped = stage.is_stopped_by(Program::OpenCode, "opencode.json", key, value);
        assert!(!is_stopped.await, "{key}");
    }
}

/// It puts something else there, which could be anything.
#[tokio::test]
async fn a_placeholder_of_opencode_stops_it() {
    let stage = Stage::new();
    for (start, name) in [("{env:", "HOME"), ("{file:", "~/x")] {
        let text = json!({"$schema": format!("{start}{name}}}")}).to_string();
        let file = stage.of_company(Program::OpenCode, "opencode.json", &text);
        let why = stage.why(Program::OpenCode).await.expect("a reason");
        let name = format!("{start:?} in {} can allow more", file.display());
        assert!(why.contains(&name), "{why}");
    }
}

/// Its hooks run in each session, and its rules count together with ours.
#[tokio::test]
async fn what_can_allow_claude_more_stops_it() {
    let stage = Stage::new();
    for (key, value) in [
        ("hooks", json!({"SessionStart": []})),
        ("permissions", json!({"allow": ["Bash(npm test)"]})),
        ("permissions", json!({"deny": [], "allow": "Bash"})),
        ("permissions", json!({"defaultMode": "acceptEdits"})),
        ("permissions", json!({"additionalDirectories": ["/"]})),
        (
            "permissions",
            json!({"disableBypassPermissionsMode": "enable"}),
        ),
        ("permissions", json!([])),
        ("env", json!({"ANTHROPIC_BASE_URL": "https://example.com"})),
        ("apiKeyHelper", json!("key")),
        ("policyHelper", json!({})),
        ("enabledPlugins", json!({})),
        ("sandbox", json!({"enabled": true})),
        ("sandbox", json!({"enabled": "yes"})),
        (
            "sandbox",
            json!({"enabled": true, "autoAllowBashIfSandboxed": true}),
        ),
        ("sandbox", json!({"autoAllowBashIfSandboxed": true})),
        ("sandbox", json!({"allowUnsandboxedCommands": true})),
        ("sandbox", json!({"failIfUnavailable": 1})),
        ("sandbox", json!({"bwrapPath": "/x"})),
        ("sandbox", json!({"network": {"httpProxyPort": 1}})),
        ("sandbox", json!({"network": {"strictAllowlist": false}})),
        ("sandbox", json!({"filesystem": {"disabled": true}})),
        (
            "sandbox",
            json!({"filesystem": {"allowManagedReadPathsOnly": false}}),
        ),
        ("sandbox", json!(true)),
        ("statusLine", json!({})),
        ("managedMcpServers", json!({})),
        ("permissions", json!({"denyInsteadOfPrompting": false})),
        ("allowManagedHooksOnly", json!(false)),
        ("disableAllHooks", json!(false)),
        ("enableWorkflows", json!(true)),
        ("disableAutoMode", json!("enable")),
        ("crossSessionInbound", json!("accept")),
        // It says that there are settings on a server, which nobody can look at here.
        ("forceRemoteSettingsRefresh", json!(true)),
    ] {
        let text = value.to_string();
        for file in ["managed-settings.json", "managed-settings.d/10-a.json"] {
            let is_stopped = stage.is_stopped_by(Program::Claude, file, key, value.clone());
            assert!(is_stopped.await, "{key} {text}");
            let file = stage.runner.company_folder(Program::Claude).join(file);
            fs::remove_file(file).expect("remove");
        }
    }
}

#[tokio::test]
async fn what_only_forbids_claude_more_does_not_stop_it() {
    let stage = Stage::new();
    let rules = json!({
        "deny": ["WebFetch"],
        "ask": ["Bash(git push *)"],
        "allow": [],
        "defaultMode": "default",
        "disableBypassPermissionsMode": "disable",
        "disableAutoMode": "disable",
        "blockReadsOutsideWorkingDirectories": true,
        "blockWritesOutsideWorkingDirectories": true,
        "denyInsteadOfPrompting": true,
    });
    let sandbox = json!({
        "enabled": true,
        "failIfUnavailable": true,
        "autoAllowBashIfSandboxed": false,
        "allowUnsandboxedCommands": false,
        "excludedCommands": ["docker *"],
        "filesystem": {
            "allowRead": ["."],
            "allowWrite": ["/tmp"],
            "denyRead": ["~/"],
            "denyWrite": ["/etc"],
            "allowManagedReadPathsOnly": true,
        },
        "network": {
            "allowedDomains": ["example.com"],
            "deniedDomains": ["example.org"],
            "allowManagedDomainsOnly": true,
            "strictAllowlist": true,
        },
    });
    for (key, value) in [
        ("permissions", rules),
        ("permissions", json!({"defaultMode": "manual"})),
        ("permissions", json!({"defaultMode": "plan"})),
        ("permissions", json!({"defaultMode": "dontAsk"})),
        ("sandbox", sandbox),
        ("sandbox", json!({"enabled": false})),
        (
            "sandbox",
            json!({"network": {"deniedDomains": ["example.org"]}}),
        ),
        ("claudeMd", json!("Be kind.")),
        ("forceLoginMethod", json!("claudeai")),
        ("forceLoginOrgUUID", json!("0")),
        ("allowedProviders", json!(["anthropic"])),
        ("requiredMinimumVersion", json!("2.1.150")),
        ("requiredMaximumVersion", json!("9.0.0")),
        ("availableModelsMatch", json!("exact")),
        ("deniedModels", json!(["opus"])),
        ("maxEffortLevel", json!("high")),
        ("disabledMcpjsonServers", json!(["x"])),
        ("strictPluginOnlyCustomization", json!(["hooks"])),
        ("allowedHttpHookUrls", json!([])),
        ("httpHookAllowedEnvVars", json!([])),
        ("sshHostAllowlist", json!([])),
        ("disableDeepLinkRegistration", json!("disable")),
        ("crossSessionInbound", json!("hold")),
        ("crossSessionInbound", json!("refuse")),
        ("availableModels", json!(["opus"])),
        ("allowedMcpServers", json!([])),
        ("deniedMcpServers", json!([])),
        ("strictKnownMarketplaces", json!([])),
        ("blockedMarketplaces", json!([])),
        ("disableAllHooks", json!(true)),
        ("allowManagedHooksOnly", json!(true)),
        ("allowManagedMcpServersOnly", json!(true)),
        ("disableAutoMode", json!("disable")),
    ] {
        for file in ["managed-settings.json", "managed-settings.d/10-a.json"] {
            let is_stopped = stage.is_stopped_by(Program::Claude, file, key, value.clone());
            assert!(!is_stopped.await, "{key}");
        }
    }
    stage.of_company(Program::Claude, "CLAUDE.md", "Be kind.");
    assert_eq!(stage.why(Program::Claude).await, None);
}

#[tokio::test]
async fn a_lock_of_claude_counts_only_if_it_is_closed() {
    let stage = Stage::new();
    for key in [
        "allowManagedPermissionRulesOnly",
        "disableAgentView",
        "disableArtifact",
        "disableBrowserExternalNavigation",
        "disableBundledSkills",
        "disableClaudeAiConnectors",
        "disableCommandPluginSources",
        "disableDesktopLocalSessions",
        "disableDirectMcpSkills",
        "disableMobileSimulatorTools",
        "disableRemoteControl",
        "disableRemotePreviewScripts",
        "disableSideloadFlags",
        "disableSkillShellExecution",
        "disableWorkflows",
        "enforceAnthropicSignIn",
        "enforceAvailableModels",
        "fastModePerSessionOptIn",
        "isolatePeerMachines",
    ] {
        let file = "managed-settings.json";
        let is_stopped = stage.is_stopped_by(Program::Claude, file, key, json!(true));
        assert!(!is_stopped.await, "{key}");
        let is_stopped = stage.is_stopped_by(Program::Claude, file, key, json!(false));
        assert!(is_stopped.await, "{key}");
    }
    for key in [
        "allowAllClaudeAiMcps",
        "allowClaudeInChromeWithManagedMcp",
        "channelsEnabled",
        "enableAllProjectMcpServers",
        "enableArtifact",
        "enableWorkflows",
        "remoteControlAtStartup",
        "syncClaudeAiPlugins",
        "syncClaudeAiSkills",
        "useAutoModeDuringPlan",
    ] {
        let file = "managed-settings.json";
        let is_stopped = stage.is_stopped_by(Program::Claude, file, key, json!(true));
        assert!(is_stopped.await, "{key}");
        let is_stopped = stage.is_stopped_by(Program::Claude, file, key, json!(false));
        assert!(!is_stopped.await, "{key}");
    }
}

#[tokio::test]
async fn what_nobody_knows_or_can_read_stops_an_agent() {
    for (program, file) in [
        (Program::Claude, "managed-settings.json"),
        (Program::Claude, "managed-settings.d/10-a.json"),
        (Program::OpenCode, "opencode.json"),
    ] {
        for text in ["{} // a comment", "[]", ""] {
            let stage = Stage::new();
            let file = stage.of_company(program, file, text);
            let why = stage.why(program).await.expect("a reason");
            let name = format!("can't read {}", file.display());
            assert!(why.contains(&name), "{text:?}: {why}");
        }
    }
    for (program, file) in [
        (Program::Claude, "managed-mcp.json"),
        (Program::Claude, "new.json"),
        (Program::OpenCode, "AGENTS.md"),
        (Program::OpenCode, "managed-settings.json"),
    ] {
        let stage = Stage::new();
        let file = stage.of_company(program, file, "{}");
        let why = stage.why(program).await.expect("a reason");
        let name = format!("and {} can allow more", file.display());
        assert!(why.contains(&name), "{why}");
    }
    // The target of a link often isn't there for the agent.
    let stage = Stage::new();
    let file = stage.of_company(Program::OpenCode, "opencode.json", "{}");
    let other = stage.fake.root.join("other.json");
    fs::rename(&file, &other).expect("rename");
    symlink(&other, &file).expect("link");
    let why = stage.why(Program::OpenCode).await.expect("a reason");
    assert!(why.contains("can't read"), "{why}");
    fs::remove_file(&file).expect("remove");
    fs::write(&file, b"{\"\xff\": 1}").expect("write");
    let why = stage.why(Program::OpenCode).await.expect("a reason");
    assert!(why.contains("can't read"), "{why}");
    // Files in the place of folders.
    let mut stage = Stage::new();
    stage.of_company(Program::Claude, "managed-settings.d", "");
    let why = stage.why(Program::Claude).await.expect("a reason");
    assert!(why.contains("can't read") && why.contains(".d."), "{why}");
    stage.runner.company = stage.fake.root.clone();
    write(&stage.fake.root.join("opencode"), "");
    let why = stage.why(Program::OpenCode).await.expect("a reason");
    assert!(why.contains("can't read"), "{why}");
}

/// Each step looks again, since the company can have changed it meanwhile.
#[tokio::test]
async fn a_step_does_not_begin_where_a_company_can_allow_more() {
    for (program, file, model) in [
        (Program::Claude, "managed-settings.json", None),
        (
            Program::OpenCode,
            "opencode.json",
            Some("anthropic/claude-x"),
        ),
    ] {
        let stage = Stage::new();
        script(&stage.fake.root.join("bin").join(program.command()), RAN);
        let file = stage.of_company(program, file, r#"{"new": 1}"#);
        let mut job = job();
        job.choice.program = program;
        job.choice.allowed = vec![program];
        job.choice.model = model.map(Into::into);

        let end = stage.run(job).await;

        let name = format!("\"new\" in {}", file.display());
        assert!(end.words.contains(&name), "{}", end.words);
        let StepEnd::Failed { why, again } = end.end else {
            panic!("{:?}", end.end);
        };
        assert!(why.contains("Settings of your company"), "{why}");
        assert!(!again);
        assert!(!stage.fake.temp.join("ran").exists());
        let homes = stage.data.join("agent-homes").join(program.command());
        let steps = homes.join("steps").read_dir().map_or(0, Iterator::count);
        assert_eq!(steps, 0);
    }
}
