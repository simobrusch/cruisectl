//! The options, variables and hosts of each program.

use serde_json::json;

use super::*;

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
            "Read(//**/cruisectl-task.md)",
            // It ends the list of tools before it.
            "--session-id",
            ID,
            FIRST_WORDS,
        ]
    );
    assert_eq!(
        variables(&start),
        [
            ("CLAUDE_CONFIG_DIR", "/h"),
            ("DISABLE_AUTOUPDATER", "1"),
            ("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1"),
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
            "--deny-tool=read(/h/config.json)",
            "--deny-tool=write(/h/config.json)",
            "--model=gpt-5.4",
            &format!("--session-id={ID}"),
            &format!("--interactive={FIRST_WORDS}"),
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

    let last = &start.arguments[5..];
    assert_eq!(last, [format!("--resume={ID}")]);
}

#[test]
fn open_code_1_goes_on_with_the_only_conversation_in_its_home() {
    let new = start(&job(Program::OpenCode), OPEN_CODE_1);
    let old = start(&resumed(Program::OpenCode), OPEN_CODE_1);

    assert_eq!(new.program, "opencode");
    let model = "--model=anthropic/claude-x";
    assert_eq!(new.arguments, [model, &format!("--prompt={FIRST_WORDS}")]);
    assert_eq!(old.arguments, [model, "--continue"]);
}

#[test]
fn open_code_2_gets_an_id_that_it_accepts() {
    let new = start(&job(Program::OpenCode), OPEN_CODE_2);
    let old = start(&resumed(Program::OpenCode), OPEN_CODE_2);

    // It makes the conversation if there is none with this ID.
    let session = "--session=ses_00000000000000000000000000004a11";
    let prompt = format!("--prompt={FIRST_WORDS}");
    assert_eq!(new.arguments, ["--standalone", session, &prompt]);
    assert_eq!(old.arguments, ["--standalone", session]);
}

#[test]
fn open_code_uses_nothing_but_its_home_and_our_settings() {
    for version in [OPEN_CODE_1, OPEN_CODE_2] {
        let start = start(&job(Program::OpenCode), version);

        let all = variables(&start);
        for expected in [
            ("XDG_CONFIG_HOME", "/h/config"),
            ("XDG_DATA_HOME", "/h/data"),
            ("XDG_STATE_HOME", "/h/state"),
            ("XDG_CACHE_HOME", "/h/cache"),
            ("OPENCODE_DISABLE_PROJECT_CONFIG", "1"),
            ("OPENCODE_DISABLE_CLAUDE_CODE", "1"),
            ("OPENCODE_DISABLE_AUTOUPDATE", "1"),
            ("OPENCODE_DISABLE_MODELS_FETCH", "1"),
        ] {
            assert!(all.contains(&expected), "{version}: {expected:?}");
        }
        assert_eq!(start.network.hosts, ["api.anthropic.com"]);
    }
}

#[test]
fn open_code_1_asks_for_other_folders_but_not_for_its_task() {
    let settings = settings(&start(&job(Program::OpenCode), OPEN_CODE_1));

    assert_eq!(
        settings,
        json!({
            "share": "disabled",
            "autoupdate": false,
            "model": "anthropic/claude-x",
            "enabled_providers": ["anthropic"],
            "instructions": ["/w/AGENTS.md"],
            "permission": {
                "external_directory": { "/t/*": "allow" },
                "read": { "*/opencode/auth.json": "deny" },
                "edit": { "*/opencode/auth.json": "deny" },
            },
        })
    );
}

/// By default it would ask for no folder.
#[test]
fn open_code_2_asks_for_other_folders_but_not_for_its_task() {
    let settings = settings(&start(&job(Program::OpenCode), OPEN_CODE_2));

    let rule = |action: &str, resource: &str, effect: &str| json!({ "action": action, "resource": resource, "effect": effect });
    assert_eq!(
        settings,
        json!({
            "share": "disabled",
            "update": "disable",
            "model": "anthropic/claude-x",
            "instructions": ["/w/AGENTS.md"],
            "policies": [
                rule("provider.use", "*", "deny"),
                rule("provider.use", "anthropic", "allow"),
                rule("mcp.use", "*", "deny"),
                rule("plugin.use", "*", "deny"),
            ],
            "permissions": [
                rule("external_directory", "*", "ask"),
                rule("external_directory", "/t/*", "allow"),
            ],
        })
    );
}

#[test]
fn open_code_reaches_only_the_provider_of_its_model() {
    let mut job = job(Program::OpenCode);
    for (model, host) in [
        ("openai/gpt-5.4", "api.openai.com"),
        ("openrouter/a/b:free", "openrouter.ai"),
        ("opencode/zen", "opencode.ai"),
    ] {
        job.choice.model = Some(model.into());
        assert_eq!(start(&job, OPEN_CODE_2).network.hosts, [host]);
    }
    job.choice.model = Some("github-copilot/gpt-5.4".into());
    let copilot = start(&job, OPEN_CODE_2).network;
    let own = start(&super::job(Program::Copilot), COPILOT).network;
    assert_eq!(copilot, own);
}
