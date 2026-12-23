//! A text only goes where the user expects it.

use super::*;

const TOKEN: &str = "token-abc123";
const GATEWAY: &str = "https://me:token-abc123@gw.example.com/v1";

/// A variable that names another service, and one with a key for it.
fn names(kind: Kind) -> (&'static str, &'static str) {
    match kind {
        Kind::Claude => ("ANTHROPIC_BASE_URL", "ANTHROPIC_AUTH_TOKEN"),
        Kind::Copilot => ("COPILOT_PROVIDER_BASE_URL", "COPILOT_PROVIDER_API_KEY"),
        Kind::OpenCode1 | Kind::OpenCode2 => ("OLLAMA_BASE_URL", "OPENCODE_API_KEY"),
    }
}

async fn ask_with(fake: &Fake, choice: &Choice) -> Result<Reply, AiError> {
    run(&fake.host(), choice, &job(), &CancellationToken::new()).await
}

fn found(error: AiError) -> Vec<Service> {
    match error {
        AiError::OtherService { services, .. } => services,
        error => panic!("another error: {error:?}"),
    }
}

#[tokio::test]
async fn another_service_gets_nothing_until_the_user_agrees() {
    for kind in Kind::ALL {
        let mut fake = Fake::new(kind);
        let (address, _) = names(kind);
        fake.set_variable(address, GATEWAY);
        let mut choice = fake.choice();

        let error = ask_with(&fake, &choice).await.expect_err("refused");

        let texts = format!("{error} {error:?}");
        assert!(texts.contains(address), "{kind:?}: {texts}");
        assert!(!texts.contains("example") && !texts.contains(TOKEN));
        assert!(!fake.has("args-1") && !fake.has("questions"), "{kind:?}");
        let status = crate::ai::status(&fake.host(), &choice).await;
        assert_eq!(status.problem.as_ref(), Some(&error));
        assert!(status.version.is_some());

        choice.services = found(error);
        let expected = Some("https://gw.example.com/v1".to_string());
        assert_eq!(choice.services[0].address, expected);
        ask_with(&fake, &choice).await.expect("should answer");
        let variables = fake.get("env-1");
        assert!(variables.contains(&format!("{address}={GATEWAY}\n")));

        // The same place with another address is another service.
        choice.services[0].address = Some("https://other.example.com".into());
        let error = ask_with(&fake, &choice).await.expect_err("refused");
        assert_eq!(found(error).len(), 1);
    }
}

#[tokio::test]
async fn a_switch_counts_only_if_it_is_on() {
    let mut fake = Fake::new(Kind::Claude);
    fake.set_variable("CLAUDE_CODE_USE_BEDROCK", "0");
    fake.set_variable("ANTHROPIC_VERTEX_BASE_URL", GATEWAY);
    ask(&fake).await.expect("should answer");

    let mut fake = Fake::new(Kind::Claude);
    fake.set_variable("CLAUDE_CODE_USE_BEDROCK", "1");
    fake.set_variable("ANTHROPIC_BEDROCK_BASE_URL", GATEWAY);
    let services = found(ask(&fake).await.expect_err("refused"));
    let names: Vec<_> = services.iter().map(|one| one.setting.as_str()).collect();
    assert_eq!(
        names,
        ["CLAUDE_CODE_USE_BEDROCK", "ANTHROPIC_BEDROCK_BASE_URL"]
    );
    assert_eq!(services[0].address, None);
}

#[tokio::test]
async fn an_address_in_the_settings_of_open_code_counts() {
    let provider = json!({"ollama": {"options": {"baseURL": GATEWAY}}});
    let settings = json!({ "provider": provider }).to_string();
    for kind in [Kind::OpenCode1, Kind::OpenCode2] {
        let fake = Fake::new(kind);
        fake.reply("debug-config", &settings);
        fake.put(".config/opencode/opencode.json", &settings);
        let mut choice = fake.choice();

        let error = ask_with(&fake, &choice).await.expect_err("refused");

        assert!(!fake.has("args-1"), "{kind:?}");
        let status = crate::ai::status(&fake.host(), &choice).await;
        assert_eq!(status.problem.as_ref(), Some(&error));
        choice.services = found(error);
        assert_eq!(choice.services[0].setting, "provider.ollama");
        ask_with(&fake, &choice).await.expect("should answer");
    }
}

#[tokio::test]
async fn an_address_in_a_variable_is_the_one_that_is_used() {
    let settings = r#"{"providers": {"ollama": {"settings": {
        "baseURL": "{env:MY_GATEWAY}/x", "apiKey": "{env:MY_KEY}"
    }}}}"#;
    let mut fake = Fake::new(Kind::OpenCode2);
    fake.set_variable("MY_GATEWAY", "https://gw.example.com");
    fake.set_variable("MY_KEY", TOKEN);
    fake.put(".config/opencode/opencode.json", settings);
    let mut choice = fake.choice();

    choice.services = found(ask_with(&fake, &choice).await.expect_err("refused"));

    let address = "https://gw.example.com/x";
    assert_eq!(choice.services[0].address.as_deref(), Some(address));
    ask_with(&fake, &choice).await.expect("should answer");
    let variables = fake.get("env-1");
    assert!(variables.contains(address), "{variables}");
    assert!(variables.contains("{env:MY_KEY}") && !variables.contains(TOKEN));
}

#[tokio::test]
async fn another_github_is_another_service() {
    for name in ["GH_HOST", "COPILOT_GH_HOST"] {
        let mut fake = Fake::new(Kind::Copilot);
        fake.set_variable(name, "github.com");
        ask(&fake).await.expect("should answer");

        let mut fake = Fake::new(Kind::Copilot);
        fake.set_variable(name, "git.example.com");
        let mut choice = fake.choice();
        choice.services = found(ask_with(&fake, &choice).await.expect_err("refused"));
        ask_with(&fake, &choice).await.expect("should answer");
        assert!(
            fake.get("env-1")
                .contains(&format!("{name}=git.example.com\n"))
        );
    }
}

#[tokio::test]
async fn a_key_is_only_passed_if_the_user_names_it() {
    for kind in Kind::ALL {
        let mut fake = Fake::new(kind);
        let (_, key) = names(kind);
        fake.set_variable(key, TOKEN);
        let mut choice = fake.choice();
        choice.variables = vec![key.into()];

        let reply = ask_with(&fake, &choice).await.expect("should answer");

        assert!(fake.get("env-1").contains(&format!("{key}={TOKEN}\n")));
        assert!(reply.left_out.is_empty(), "{kind:?}: {:?}", reply.left_out);
    }
}

#[tokio::test]
async fn our_own_tokens_and_switches_are_never_passed() {
    for name in [
        "CRUISECTL_JIRA_TOKEN",
        "CRUISECTL_GITHUB_TOKEN",
        "cruisectl_jira_token",
        "COPILOT_ALLOW_ALL",
        "COPILOT_HOME",
        "COPILOT_PROVIDER_API_KEY_COMMAND",
        "OPENCODE_CONFIG_CONTENT",
        "OPENCODE_PERMISSION",
        "NODE_OPTIONS",
        "LD_PRELOAD",
        "CLAUDE_CONFIG_DIR",
        "A=B",
        "",
    ] {
        for kind in Kind::ALL {
            let mut fake = Fake::new(kind);
            fake.set_variable(name, TOKEN);
            let mut choice = fake.choice();
            choice.variables = vec![name.into()];

            let error = ask_with(&fake, &choice).await.expect_err("refused");

            assert_eq!(error, AiError::BadVariable(name.into()));
            assert!(!fake.has("questions"));
        }
    }
}
