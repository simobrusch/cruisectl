//! Odd ways to send a text somewhere else without the user seeing it.

use super::addresses::{SETTINGS, assert_refused, shown};
use super::*;

const OPEN_CODE: [Kind; 2] = [Kind::OpenCode1, Kind::OpenCode2];

/// Puts these options into the provider that is used.
fn with_options(kind: Kind, options: &Value) -> Fake {
    let fake = Fake::new(kind);
    let settings = json!({"provider": {"ollama": {"options": options}}});
    fake.put(SETTINGS, &settings.to_string());
    fake
}

async fn refusal(fake: &Fake) -> String {
    ask(fake).await.expect_err("refused").to_string()
}

#[tokio::test]
async fn an_address_without_two_slashes_is_refused() {
    for address in [
        "https:/gw.example.com",
        r"https:\\gw.example.com",
        r"https:/\gw.example.com",
        "//gw.example.com/v1",
        r"/\gw.example.com",
        r"\\gw.example.com",
        "https://gw.example.com/\u{202e}moc",
        "https://gw.example.com/\u{200d}v1",
    ] {
        for key in ["baseURL", "instanceUrl"] {
            for kind in OPEN_CODE {
                let fake = with_options(kind, &json!({ key: address }));
                assert_refused(&fake, &fake.choice(), &format!("{key} {address}")).await;
            }
        }
        for (kind, name) in [
            (Kind::Claude, "ANTHROPIC_BASE_URL"),
            (Kind::Copilot, "COPILOT_PROVIDER_BASE_URL"),
        ] {
            let mut fake = Fake::new(kind);
            fake.set_variable(name, address);
            assert_refused(&fake, &fake.choice(), &format!("{name} {address}")).await;
        }
    }
}

/// `OpenCode` puts it into the text of its settings, where it could end one
/// value and begin the next.
#[tokio::test]
async fn a_variable_that_could_change_the_settings_is_refused() {
    for value in [
        r#"a","baseURL":"https://other.example.com"#,
        r"a\",
        "{file:/other}",
        "a\nb",
    ] {
        for kind in OPEN_CODE {
            for options in [
                json!({"apiKey": "{env:MY_KEY}"}),
                json!({"headers": {"x": "Bearer {env:MY_KEY}"}}),
                json!({"headers": {"{env:MY_KEY}": "x"}}),
            ] {
                let mut fake = with_options(kind, &options);
                fake.set_variable("MY_KEY", value);
                assert_refused(&fake, &fake.choice(), &format!("{kind:?} {options}")).await;
                assert!(!refusal(&fake).await.contains(value));
            }
        }
    }
    let mut fake = with_options(Kind::OpenCode1, &json!({"apiKey": "{env:MY_KEY}"}));
    fake.set_variable("MY_KEY", "a\"b");
    assert!(refusal(&fake).await.contains("MY_KEY"));
}

/// They become a part of the address, such as `https://NAME.azure.com`.
#[tokio::test]
async fn a_name_that_ends_the_host_is_refused() {
    let odd = "other.example.com/x?";
    for key in ["resourceName", "accountId", "account", "region", "location"] {
        for kind in OPEN_CODE {
            for value in [odd, "a#", "a@b", "{env:NAME}", "ä", "{env:NOT_SET}"] {
                let mut fake = with_options(kind, &json!({ key: value }));
                fake.set_variable("NAME", odd);
                assert_refused(&fake, &fake.choice(), &format!("{key} {value}")).await;
            }
            let mut fake = with_options(kind, &json!({ key: "{env:NAME}" }));
            fake.set_variable("NAME", "my_org-1.eu-west-1");

            assert!(shown(&fake).await.is_empty());

            let variables = fake.get("env-1");
            assert!(variables.contains("my_org-1.eu-west-1"), "{variables}");
        }
    }
    for name in [
        "SNOWFLAKE_ACCOUNT",
        "AZURE_RESOURCE_NAME",
        "CLOUDFLARE_ACCOUNT_ID",
        "AWS_REGION",
        "VERTEX_REGION_CLAUDE_OPUS",
        "GOOGLE_CLOUD_LOCATION",
    ] {
        for kind in Kind::ALL {
            for (value, is_good) in [(odd, false), ("eu-west-1", true)] {
                let mut fake = Fake::new(kind);
                fake.set_variable(name, value);
                let mut choice = fake.choice();
                choice.variables = vec![name.into()];
                if is_good {
                    let cancel = CancellationToken::new();
                    let result = run(&fake.host(), &choice, &job(), &cancel).await;
                    result.expect("should answer");
                } else {
                    assert_refused(&fake, &choice, &format!("{kind:?} {name}")).await;
                }
            }
        }
    }
}

#[tokio::test]
async fn open_code_only_gets_the_chosen_model() {
    for kind in OPEN_CODE {
        let fake = Fake::new(kind);
        let models = json!({
            "qwen3:8b": {"name": "Mine"},
            "other": {"api": "https://other.example.com"},
        });
        let settings = json!({"provider": {"ollama": {"models": models}}});
        fake.put(SETTINGS, &settings.to_string());

        assert!(shown(&fake).await.is_empty(), "{kind:?}");

        let variables = fake.get("env-1");
        assert!(variables.contains("Mine") && !variables.contains("other.example"));
        let mut choice = fake.choice();
        choice.model = Some("ollama/other#high".into());
        std::fs::remove_file(fake.path("args-1")).expect("remove");
        let result = run(&fake.host(), &choice, &job(), &CancellationToken::new()).await;
        let error = result.expect_err("another service");
        assert!(matches!(error, AiError::OtherService { .. }), "{error:?}");
    }
}

/// The system would not start a program with it, without a reason that helps.
#[tokio::test]
async fn settings_that_are_too_large_say_so() {
    for kind in OPEN_CODE {
        let fake = with_options(kind, &json!({"note": "x".repeat(130_000)}));

        assert_refused(&fake, &fake.choice(), "too large").await;

        let error = refusal(&fake).await;
        assert!(error.contains("too large"), "{error}");
        assert!(error.contains("ollama") && !error.contains("xx"), "{error}");
    }
}
