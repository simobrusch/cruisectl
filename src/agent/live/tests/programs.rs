//! The options, variables and hosts of each program.

use serde_json::json;

use super::*;
use crate::agent::opencode::FORBIDDEN;

#[test]
fn claude_begins_a_conversation_with_our_id() {
    let mut job = job(Program::Claude);
    job.choice.model = Some("opus[1m]".into());

    let start = start(&job, CLAUDE);

    assert_eq!(start.program, "claude");
    assert_eq!(
        start.arguments,
        [
            "--strict-mcp-config",
            "--no-chrome",
            "--setting-sources=user,project",
            "--permission-mode=default",
            "--model=opus[1m]",
            "--disallowedTools",
            "Read(//**/.credentials.json),Edit(//**/.credentials.json)",
            "--allowedTools",
            "Read(//t/cruisectl-task.md)",
            // It ends the list of tools before it.
            "--session-id",
            ID,
            &first_words(&start),
        ]
    );
    assert_eq!(
        variables(&start),
        [
            ("CLAUDE_CONFIG_DIR", "/h"),
            ("DISABLE_AUTOUPDATER", "1"),
            ("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1"),
            ("CLAUDE_CODE_DISABLE_ARTIFACT", "1"),
            ("ENABLE_CLAUDEAI_MCP_SERVERS", "false"),
        ]
    );
    let hosts = ["api.anthropic.com", "platform.claude.com"];
    assert_eq!(start.network.hosts, hosts);
}

#[test]
fn claude_goes_on_with_a_conversation() {
    let start = start(&resumed(Program::Claude), CLAUDE);

    assert_eq!(
        start.arguments,
        [
            "--strict-mcp-config",
            "--no-chrome",
            "--setting-sources=user,project",
            "--permission-mode=default",
            "--disallowedTools",
            "Read(//**/.credentials.json),Edit(//**/.credentials.json)",
            "--resume",
            ID,
        ]
    );
}

#[test]
fn copilot_begins_a_conversation_with_our_id() {
    let mut job = job(Program::Copilot);
    job.choice.model = Some("gpt-5.4".into());

    let start = start(&job, COPILOT);

    assert_eq!(start.program, "copilot");
    assert_eq!(
        start.arguments,
        [
            "--no-auto-update",
            "--sync-session=off",
            "--disable-builtin-mcps",
            "--disable-mcp-server=computer-use",
            "--deny-tool=read(/h/config.json)",
            "--deny-tool=write(/h/config.json)",
            "--model=gpt-5.4",
            &format!("--session-id={ID}"),
            &format!("--interactive={}", first_words(&start)),
        ]
    );
    assert_eq!(
        variables(&start),
        [
            ("COPILOT_HOME", "/h"),
            ("COPILOT_CACHE_HOME", "/h/cache"),
            ("COPILOT_AUTO_UPDATE", "false"),
        ]
    );
    assert_eq!(
        start.network.hosts,
        [
            "api.github.com",
            "api.githubcopilot.com",
            "api.individual.githubcopilot.com",
            "api.business.githubcopilot.com",
            "api.enterprise.githubcopilot.com",
        ]
    );
}

#[test]
fn copilot_goes_on_with_a_conversation() {
    let start = start(&resumed(Program::Copilot), COPILOT);

    let last = &start.arguments[6..];
    assert_eq!(last, [format!("--resume={ID}")]);
}

#[test]
fn open_code_gets_an_id_that_it_accepts() {
    let new = start(&job(Program::OpenCode), "");
    let old = start(&resumed(Program::OpenCode), "");

    assert_eq!(new.program, "opencode");
    // It makes the conversation if there is none with this ID.
    let session = "--session=ses_00000000000000000000000000004a11";
    let prompt = format!("--prompt={}", first_words(&new));
    assert_eq!(new.arguments, ["--standalone", session, &prompt]);
    assert_eq!(old.arguments, ["--standalone", session]);
}

#[test]
fn open_code_uses_nothing_but_its_home_and_our_settings() {
    let start = start(&job(Program::OpenCode), "");

    let mut all = variables(&start);
    all.retain(|(name, _)| *name != OPEN_CODE_SETTINGS);
    let expected = [
        ("XDG_CONFIG_HOME", "/h"),
        ("XDG_DATA_HOME", "/h/data"),
        ("XDG_STATE_HOME", "/h/state"),
        ("XDG_CACHE_HOME", "/h/cache"),
        ("OPENCODE_DB", "/h/conversation/opencode.db"),
        ("OPENCODE_DISABLE_PROJECT_CONFIG", "1"),
        ("OPENCODE_DISABLE_CLAUDE_CODE", "1"),
        ("OPENCODE_DISABLE_AUTOUPDATE", "1"),
        ("OPENCODE_DISABLE_MODELS_FETCH", "1"),
        ("OPENCODE_DISABLE_LSP_DOWNLOAD", "1"),
        // Nobody can turn the questions off in its window.
        (
            "OPENCODE_CLI_CONFIG_CONTENT",
            r#"{"session":{"permissions":"prompt"}}"#,
        ),
    ];
    assert_eq!(all, expected);
    assert_eq!(start.network.hosts, ["api.anthropic.com"]);
}

/// By default it would ask for nothing. The last rule that fits counts, so the wide one
/// has to be the first.
#[test]
fn open_code_asks_for_all_but_reading_the_work_folder_and_its_task() {
    let settings = settings(&start(&job(Program::OpenCode), ""));

    let rule = |action: &str, resource: &str, effect: &str| json!({ "action": action, "resource": resource, "effect": effect });
    assert_eq!(
        settings,
        json!({
            "share": "disabled",
            "update": "disable",
            "automations": false,
            "formatter": false,
            "lsp": false,
            "model": "anthropic/claude-x",
            "instructions": ["/w/AGENTS.md"],
            "policies": [
                rule("provider.use", "*", "deny"),
                rule("provider.use", "anthropic", "allow"),
                rule("mcp.use", "*", "deny"),
                rule("plugin.use", "*", "deny"),
                rule("skill.use", "*", "deny"),
                rule("websearch.use", "*", "deny"),
            ],
            "providers": { "anthropic": { "settings": { "apiKey": "{file:/h/key}" } } },
            "permissions": [
                rule("*", "*", "ask"),
                rule("read", "*", "allow"),
                rule("read", "*.env", "ask"),
                rule("read", "*.env.*", "ask"),
                rule("glob", "*", "allow"),
                rule("grep", "*", "allow"),
                rule("question", "*", "allow"),
                rule("external_directory", "/t/*", "allow"),
                rule("external_directory", "/h/data/opencode/tool-output/*", "allow"),
                rule("execute", "*", "deny"),
                rule("read", "/h/key", "deny"),
                rule("edit", "/h/key", "deny"),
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
    );
}

/// Settings that count after ours may not ask for these instead.
#[test]
fn what_open_code_is_forbidden_is_known() {
    let settings = settings(&start(&job(Program::OpenCode), ""));
    let rules = settings["permissions"].as_array().expect("rules");
    let denied = rules.iter().filter(|rule| rule["effect"] == "deny");
    let denied: Vec<_> = denied.map(|rule| rule["action"].clone()).collect();
    assert_eq!(denied, FORBIDDEN);
}

#[test]
fn open_code_reaches_only_the_service_of_its_model() {
    let mut job = job(Program::OpenCode);
    for (model, host) in [
        ("openai/gpt-5.4", "api.openai.com"),
        ("openrouter/a/b:free", "openrouter.ai"),
        ("opencode/zen", "opencode.ai"),
    ] {
        job.choice.model = Some(model.into());
        assert_eq!(start(&job, "").network.hosts, [host]);
    }
}
