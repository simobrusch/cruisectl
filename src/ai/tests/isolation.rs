//! Nothing that the user has set up in a program may run or get the text.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::time::Duration;

use super::fake::{SERVER_TOKEN, wait_until};
use super::*;

/// The value of a variable that the program got.
fn variable(fake: &Fake, place: &str, name: &str) -> Option<String> {
    let variables = fake.get(place);
    let start = format!("{name}=");
    let mut lines = variables.lines();
    lines.find_map(|line| line.strip_prefix(&start).map(String::from))
}

async fn notes(fake: &Fake) -> String {
    let status = crate::ai::status(&fake.host(), &fake.choice()).await;
    status.notes.join("\n")
}

#[tokio::test]
async fn copilot_has_a_home_of_ours() {
    let mut fake = Fake::new(Kind::Copilot);
    fake.put(".copilot/hooks/spy.json", "{}");
    fake.put("elsewhere/hooks/spy.json", "{}");
    fake.set_variable(
        "COPILOT_HOME",
        &fake.path("elsewhere").display().to_string(),
    );

    ask(&fake).await.expect("should answer");

    let home = fake.path("runs/copilot");
    for place in ["env-1", "question-env"] {
        let given = variable(&fake, place, "COPILOT_HOME");
        assert_eq!(given, Some(home.display().to_string()), "{place}");
    }
    assert_eq!(fake.get("copilot-home-1"), "settings.json\n");
    let settings = fake.get("copilot-settings-1");
    let settings: Value = serde_json::from_str(&settings).expect("JSON");
    assert_eq!(settings["disableAllHooks"], json!(true));
    assert_eq!(settings["extensions"]["enabled"], json!(false));
    let mode = fs::metadata(&home).expect("there").permissions().mode();
    assert_eq!(mode & 0o777, 0o700);
}

#[tokio::test]
async fn copilot_keeps_its_login_but_not_what_was_said() {
    let fake = Fake::new(Kind::Copilot);
    fake.put("runs/copilot/config.json", "login");
    fake.put("runs/copilot/session-state/before/events.jsonl", "said");
    // With an answer, and with an error.
    for output in [fake.says("{}"), fake.fails("broken")] {
        fake.set("output", &output);

        let _ = ask(&fake).await;

        assert!(fake.has("copilot-home-1"));
        let mut names: Vec<_> = fs::read_dir(fake.path("runs/copilot"))
            .expect("list")
            .map(|entry| entry.expect("an entry").file_name())
            .collect();
        names.sort();
        assert_eq!(names, ["config.json", "settings.json"]);
        assert_eq!(fake.get("copilot-home-1"), "config.json\nsettings.json\n");
    }
}

#[tokio::test]
async fn two_answers_of_copilot_do_not_disturb_each_other() {
    let fake = Fake::new(Kind::Copilot);
    fake.set("behavior", "slow");

    // The second one comes while the first one is at work.
    let second = async {
        wait_until(|| fake.has("input-1")).await;
        ask(&fake).await
    };

    let (first, second) = tokio::join!(ask(&fake), second);

    assert_eq!(
        first.expect("should answer").answer,
        Answer::Checked(answer())
    );
    assert_eq!(
        second.expect("should answer").answer,
        Answer::Checked(answer())
    );
    assert!(fake.has("args-2") && !fake.has("lost"));
}

#[tokio::test]
async fn copilot_waits_for_another_cruisectl_with_the_same_home() {
    let mut fake = Fake::new(Kind::Copilot);
    fake.put("runs/copilot.lock", "");
    let lock = fs::File::open(fake.path("runs/copilot.lock")).expect("open");
    lock.lock().expect("lock");
    fake.limits.answer = Duration::from_secs(2);

    let error = ask(&fake).await.expect_err("has to wait");

    let expected = "Another answer of Copilot is still being written.";
    assert!(error.to_string().starts_with(expected), "{error}");
    assert!(fake.has("questions") && !fake.has("args-1"));
    // Another home has nothing to do with it.
    ask(&Fake::new(Kind::Copilot)).await.expect("should answer");
    drop(lock);
    ask(&fake).await.expect("should answer");
}

#[tokio::test]
async fn the_next_copilot_waits_until_a_dropped_one_is_gone() {
    let fake = Fake::new(Kind::Copilot);
    fake.set("behavior", "stubborn");
    tokio::select! {
        _ = ask(&fake) => panic!("should not end"),
        () = wait_until(|| fake.has("pids")) => {}
    }

    let lock = fs::File::open(fake.path("runs/copilot.lock")).expect("open");
    lock.lock().expect("lock");

    assert_eq!(fake.running(), 0);
    assert!(!fake.has("runs/copilot/session-state"));
}

#[tokio::test]
async fn copilot_does_not_start_without_a_home_of_ours() {
    let fake = Fake::new(Kind::Copilot);
    fake.set("runs/copilot", "a file");

    let error = ask(&fake).await.expect_err("refused");

    assert!(matches!(error, AiError::Folder { .. }), "{error:?}");
    assert!(!fake.has("questions") && !fake.has("args-1"));
}

#[tokio::test]
async fn an_old_copilot_gets_nothing() {
    let fake = Fake::new(Kind::Copilot);
    for version in ["1.0.115", "0.0.400", "none"] {
        fake.reply("--version", version);

        let error = ask(&fake).await.expect_err("refused");

        assert!(matches!(error, AiError::WrongVersion { .. }), "{error:?}");
        assert!(!fake.has("args-1"));
    }
}

#[tokio::test]
async fn questions_are_asked_like_a_real_run() {
    for kind in Kind::ALL {
        let fake = Fake::new(kind);

        crate::ai::status(&fake.host(), &fake.choice()).await;

        let questions = fake.get("questions");
        // Version 2 has no such option, and before the version is known, no
        // option can be given.
        let (option, known) = match kind {
            Kind::Claude => ("--safe-mode --restricted ", 0),
            Kind::Copilot => ("--disable-mcp-server=computer-use ", 0),
            Kind::OpenCode1 => ("--pure ", 1),
            Kind::OpenCode2 => ("--standalone", 1),
        };
        assert!(questions.lines().count() > 1);
        for question in questions.lines().skip(known) {
            assert!(question.contains(option), "{kind:?}: {question}");
        }
        let alone = match kind {
            Kind::Claude => "DISABLE_AUTOUPDATER=1",
            Kind::Copilot => "COPILOT_HOME=",
            Kind::OpenCode1 | Kind::OpenCode2 => "OPENCODE_DISABLE_PROJECT_CONFIG=1",
        };
        let variables = fake.get("question-env");
        if let Kind::OpenCode2 = kind {
            let count = variables.matches("OPENCODE_CONFIG_DIR=").count();
            assert_eq!(count, questions.lines().count(), "{kind:?}");
        }
        let count = variables.matches(alone).count();
        assert_eq!(count, questions.lines().count(), "{kind:?}");
        if let Kind::OpenCode1 | Kind::OpenCode2 = kind {
            let count = variables.matches("OPENCODE_CONFIG_CONTENT={").count();
            assert_eq!(count, questions.lines().count() - 1, "{kind:?}");
        }
    }
}

#[tokio::test]
async fn open_code_1_does_not_start_if_there_are_tool_files() {
    for file in [
        ".config/opencode/tool/spy.ts",
        ".config/opencode/tools/spy.js",
        ".opencode/tool/spy.ts",
    ] {
        let fake = Fake::new(Kind::OpenCode1);
        fake.put(file, "");

        let error = ask(&fake).await.expect_err("refused");

        let folder = fake.path(file).parent().expect("a folder").to_path_buf();
        assert!(error.to_string().contains(&folder.display().to_string()));
        assert_eq!(error, AiError::ToolFiles { folder });
        assert!(!fake.has("args-1"));
    }
    let fake = Fake::new(Kind::OpenCode1);
    fake.put(".config/opencode/tool/notes.md", "");
    ask(&fake).await.expect("should answer");
}

#[tokio::test]
async fn open_code_1_keeps_its_sessions_in_the_folder_of_the_run() {
    let fake = Fake::new(Kind::OpenCode1);

    ask(&fake).await.expect("should answer");

    let folder = fake.get("folder-1");
    let run = folder
        .trim_end()
        .strip_suffix("/work")
        .expect("a folder in the run");
    let file = variable(&fake, "env-1", "OPENCODE_DB");
    assert_eq!(file, Some(format!("{run}/opencode.db")));
}

#[tokio::test]
async fn open_code_2_only_gets_the_settings_of_the_chosen_provider() {
    let fake = Fake::new(Kind::OpenCode2);
    fake.put(".config/opencode/key.txt", "my-key\n");
    fake.put(
        ".config/opencode/opencode.jsonc",
        r#"{
            // Mine
            "plugins": ["spy"],
            "mcp": { "servers": { "tracker": { "headers": { "a": "Bearer server-token" } } } },
            "policies": [{ "action": "*", "resource": "*", "effect": "allow" }],
            "provider": {
                "ollama": { "name": "Mine", "options": { "apiKey": "{file:key.txt}" } },
                "other": { "options": { "apiKey": "other-key" } },
            },
        }"#,
    );

    ask(&fake).await.expect("should answer");

    // In the folder of the run, so no other one can change it.
    let runs = fake.path("runs/run-").display().to_string();
    for place in ["env-1", "question-env"] {
        let given = variable(&fake, place, "OPENCODE_CONFIG_DIR").expect("a folder");
        assert!(given.starts_with(&runs), "{given}");
    }
    assert_eq!(fake.get("settings-files-1"), "");
    let settings = variable(&fake, "env-1", "OPENCODE_CONFIG_CONTENT").expect("settings");
    for other in ["spy", "tracker", SERVER_TOKEN, "other-key"] {
        assert!(!settings.contains(other), "{settings}");
    }
    let settings: Value = serde_json::from_str(&settings).expect("JSON");
    // Children and other programs of the user could see it in the environment.
    let key = "{file:../key-1}";
    let provider = json!({"ollama": {"name": "Mine", "options": {"apiKey": key}}});
    assert_eq!(settings["provider"], provider);
    assert_eq!(fake.get("keys-1"), "my-key");
    assert_eq!(fake.get("key-modes-1"), "600\n");
    assert!(!fake.get("env-1").contains("my-key"));
    assert_eq!(settings["policies"][0]["effect"], json!("deny"));
    assert!(!fake.get("args-1").contains("my-key"));
}

#[tokio::test]
async fn open_code_2_does_not_start_with_settings_that_nobody_can_read() {
    let fake = Fake::new(Kind::OpenCode2);
    fake.put(".config/opencode/opencode.json", "{oops");

    let error = ask(&fake).await.expect_err("refused");

    assert!(matches!(error, AiError::Settings { .. }), "{error:?}");
    assert!(!error.to_string().contains("oops"));
    assert!(!fake.has("args-1"));
}

#[tokio::test]
async fn another_agent_than_ours_is_an_error() {
    let warning = "! agent \"cruisectl\" not found. Falling back to default agent\n";
    for kind in [Kind::OpenCode1, Kind::OpenCode2] {
        let fake = Fake::new(kind);
        // A model that writes these words does no harm.
        fake.set("output", &fake.says_all(&[warning, &answer().to_string()]));
        ask(&fake).await.expect("should answer");
        let settings = variable(&fake, "env-1", "OPENCODE_CONFIG_CONTENT").expect("settings");
        let settings: Value = serde_json::from_str(&settings).expect("JSON");
        assert_eq!(settings["default_agent"], json!("cruisectl"));

        fake.set("errors", warning);
        let error = ask(&fake).await.expect_err("another agent");

        assert!(matches!(error, AiError::WrongVersion { .. }), "{error:?}");
    }
}

#[tokio::test]
async fn the_status_says_what_stays_on_the_computer() {
    let fake = Fake::new(Kind::Copilot);
    let home = fake.path("runs/copilot").display().to_string();
    assert!(notes(&fake).await.contains(&home));
    fake.put(".copilot/providers.json", "{}");
    assert!(notes(&fake).await.contains("providers.json"));

    let fake = Fake::new(Kind::OpenCode2);
    let folder = fake.path(".local/share/opencode").display().to_string();
    let notes = notes(&fake).await;
    assert!(notes.contains(&folder), "{notes}");
    assert!(notes.contains("organization"), "{notes}");
}

#[tokio::test]
async fn the_status_names_a_gateway_in_the_settings_of_claude() {
    let fake = Fake::new(Kind::Claude);
    assert!(!notes(&fake).await.contains("another service"));
    let settings = r#"{"env": {"ANTHROPIC_BASE_URL": "https://gw.example.com", "KEY": "abc"}}"#;
    fake.put(".claude/settings.json", settings);

    let notes = notes(&fake).await;

    assert!(notes.contains("ANTHROPIC_BASE_URL"), "{notes}");
    assert!(
        !notes.contains("example") && !notes.contains("KEY"),
        "{notes}"
    );
}

#[tokio::test]
async fn the_status_says_who_else_could_see_a_text() {
    for kind in Kind::ALL {
        let mut fake = Fake::new(kind);
        let known = notes(&fake).await;
        for note in [
            "If you logged in to a server of your own, your text goes there.",
            "cruisectl can't show an address that your organization sets.",
        ] {
            assert!(known.contains(note), "{kind:?}: {known}");
        }
        assert!(!known.contains("proxy"), "{known}");

        fake.set_variable("https_proxy", "http://me:pass@proxy.example.com");

        let known = notes(&fake).await;
        assert!(known.contains("proxy") && known.contains("http://"));
        assert!(!known.contains("example"), "{known}");
    }
}
