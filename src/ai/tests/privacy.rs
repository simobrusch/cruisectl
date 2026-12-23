//! What a program gets to see, and what others get to see of it.

use super::fake::SERVER_TOKEN;
use super::*;

/// Set in the environment of every test here.
const TOKEN: &str = "token-abc123";

#[tokio::test]
async fn the_prompt_never_shows_in_the_arguments() {
    for kind in Kind::ALL {
        let fake = Fake::new(kind);
        // Both tries.
        fake.set("output", &fake.says("no"));

        ask(&fake).await.expect("should answer");

        for number in [1, 2] {
            let input = fake.get(&format!("input-{number}"));
            assert!(input.contains(PRIVATE), "{kind:?}: {input}");
            assert!(input.contains("Write a story."));
            for place in ["args", "env"] {
                let text = fake.get(&format!("{place}-{number}"));
                assert!(!text.contains("PAY-7"), "{kind:?}: {text}");
                assert!(!text.contains("Write a story."), "{kind:?}: {text}");
            }
        }
    }
}

fn dangerous(kind: Kind) -> &'static [&'static str] {
    match kind {
        Kind::Claude => &["ANTHROPIC_API_KEY", "CLAUDE_CODE_OAUTH_TOKEN"],
        Kind::Copilot => &["GH_TOKEN", "COPILOT_ALLOW_ALL"],
        Kind::OpenCode1 | Kind::OpenCode2 => &["ANTHROPIC_API_KEY", "OPENAI_API_KEY"],
    }
}

#[tokio::test]
async fn tokens_never_reach_the_program() {
    for kind in Kind::ALL {
        let mut fake = Fake::new(kind);
        let others = [
            "CRUISECTL_JIRA_TOKEN",
            "AWS_SECRET_ACCESS_KEY",
            "LD_PRELOAD_X",
        ];
        for name in others.iter().chain(dangerous(kind)) {
            fake.set_variable(name, TOKEN);
        }
        fake.set_variable("LANG", "de_CH.UTF-8");
        fake.set_variable("HTTPS_PROXY", "http://proxy:8080");

        let reply = ask(&fake).await.expect("should answer");
        crate::ai::status(&fake.host(), &fake.choice()).await;
        // Cargo sets this one for the test itself.
        let of_this_process = "CARGO_MANIFEST_DIR";
        assert!(std::env::var_os(of_this_process).is_some());

        for place in ["env-1", "question-env"] {
            let variables = fake.get(place);
            assert!(!variables.contains(TOKEN), "{kind:?}: {variables}");
            assert!(!variables.contains(of_this_process), "{variables}");
            assert!(variables.contains("LANG=de_CH.UTF-8\n"));
            assert!(variables.contains("HTTPS_PROXY=http://proxy:8080\n"));
        }
        assert_eq!(reply.left_out, dangerous(kind));
    }
}

#[tokio::test]
async fn a_left_out_login_is_named_but_not_shown() {
    for kind in Kind::ALL {
        let mut fake = Fake::new(kind);
        fake.set_variable(dangerous(kind)[0], TOKEN);
        // An empty one changes nothing.
        fake.set_variable(dangerous(kind)[1], "");
        fake.set("output", &fake.fails(fake.login_error()));

        let error = ask(&fake).await.expect_err("not logged in").to_string();

        assert!(error.contains(dangerous(kind)[0]), "{error}");
        assert!(!error.contains(dangerous(kind)[1]), "{error}");
        assert!(!error.contains(TOKEN), "{error}");
    }
}

#[tokio::test]
async fn no_error_repeats_what_the_program_said() {
    for kind in Kind::ALL {
        let fake = Fake::new(kind);
        fake.set("errors", PRIVATE);
        for (output, code) in [
            (fake.fails(PRIVATE), "0"),
            (fake.says(PRIVATE), "1"),
            (PRIVATE.into(), "0"),
        ] {
            fake.set("output", &output);
            fake.set("code", code);

            let error = ask(&fake).await.expect_err("failed");

            let texts = format!("{error} {error:?}");
            assert!(!texts.contains("PAY-7"), "{kind:?}: {texts}");
        }
    }
}

#[tokio::test]
async fn the_folder_is_empty_and_removed() {
    for kind in Kind::ALL {
        for (behavior, output) in [("", "good"), ("untidy", "good"), ("", "bad")] {
            let fake = Fake::new(kind);
            fake.set("behavior", behavior);
            if output == "bad" {
                fake.set("output", &fake.fails("broken"));
            }

            let result = ask(&fake).await;

            assert_eq!(result.is_ok(), output == "good", "{kind:?}: {result:?}");
            assert_eq!(fake.get("files-1"), "", "{kind:?}");
            assert_eq!(fake.get("mode-1"), "700\n");
            let folder = fake.get("folder-1");
            assert!(folder.contains("/runs/"), "{folder}");
            assert_eq!(fake.folders(), 0, "{kind:?} {behavior}");
        }
    }
}

/// What the program is started with.
fn arguments(kind: Kind) -> Vec<String> {
    let schema = job().shape.schema().to_string();
    let arguments: &[&str] = match kind {
        Kind::Claude => &[
            "-p",
            "--safe-mode",
            "--restricted",
            "--tools",
            "",
            "--strict-mcp-config",
            "--permission-prompts",
            "none",
            "--no-chrome",
            "--disable-slash-commands",
            "--no-session-persistence",
            "--output-format",
            "json",
            "--json-schema",
            &schema,
            "--system-prompt",
            prompt::RULES,
        ],
        Kind::Copilot => &[
            "--output-format=json",
            "--stream=off",
            "--available-tools=none",
            "--disable-builtin-mcps",
            "--disable-mcp-server=computer-use",
            "--no-ask-user",
            "--no-custom-instructions",
            "--no-auto-update",
            "--sync-session=off",
            "--log-level=none",
            "--no-color",
            "--disable-mcp-server=tracker",
        ],
        Kind::OpenCode1 | Kind::OpenCode2 => &[
            "run",
            if matches!(kind, Kind::OpenCode1) {
                "--pure"
            } else {
                "--standalone"
            },
            "--format=json",
            "--title=cruisectl",
            "--agent=cruisectl",
            "--model=ollama/qwen3:8b",
        ],
    };
    arguments.iter().map(ToString::to_string).collect()
}

#[tokio::test]
async fn each_program_starts_without_tools_and_servers() {
    for kind in Kind::ALL {
        let fake = Fake::new(kind);

        ask(&fake).await.expect("should answer");

        let given = fake.get("args-1");
        assert_eq!(given.lines().collect::<Vec<_>>(), arguments(kind));
        assert!(!fake.get("env-1").contains(SERVER_TOKEN), "{kind:?}");
    }
}

async fn open_code_settings(kind: Kind) -> Value {
    let fake = Fake::new(kind);
    ask(&fake).await.expect("should answer");
    let variables = fake.get("env-1");
    for name in ["PROJECT_CONFIG", "CLAUDE_CODE", "AUTOUPDATE"] {
        assert!(variables.contains(&format!("OPENCODE_DISABLE_{name}=1\n")));
    }
    let mut settings = variables
        .lines()
        .filter_map(|line| line.strip_prefix("OPENCODE_CONFIG_CONTENT="));
    serde_json::from_str(settings.next().expect("settings")).expect("JSON")
}

#[tokio::test]
async fn open_code_1_gets_settings_that_allow_nothing() {
    let settings = open_code_settings(Kind::OpenCode1).await;

    let nothing = json!({"*": "deny"});
    assert_eq!(settings["permission"], nothing);
    assert_eq!(settings["agent"]["cruisectl"]["permission"], nothing);
    assert_eq!(settings["mcp"], json!({"tracker": {"enabled": false}}));
    assert_eq!(settings["enabled_providers"], json!(["ollama"]));
    assert_eq!(settings["small_model"], json!("ollama/qwen3:8b"));
    assert_eq!(settings["share"], json!("disabled"));
}

#[tokio::test]
async fn open_code_2_gets_settings_that_allow_nothing() {
    let settings = open_code_settings(Kind::OpenCode2).await;

    let nothing = json!([{"action": "*", "resource": "*", "effect": "deny"}]);
    assert_eq!(settings["permissions"], nothing);
    assert_eq!(settings["agents"]["cruisectl"]["permissions"], nothing);
    let policies = settings["policies"].as_array().expect("a list");
    let rule = |action, resource, effect| json!({"action": action, "resource": resource, "effect": effect});
    // The last one that fits counts.
    assert_eq!(policies[0], rule("provider.use", "*", "deny"));
    assert_eq!(policies[1], rule("provider.use", "ollama", "allow"));
    for action in [
        "tool.use",
        "mcp.use",
        "skill.use",
        "plugin.use",
        "websearch.use",
    ] {
        assert!(policies.contains(&rule(action, "*", "deny")), "{action}");
    }
}
