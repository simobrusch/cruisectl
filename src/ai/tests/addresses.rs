//! The user has seen every address that a text goes to.

use super::*;

pub(super) const SETTINGS: &str = ".config/opencode/opencode.json";
const ADDRESS: &str = "https://gw.example.com/v1";

/// Agrees to all that is asked, and returns the addresses that were shown.
async fn agree(fake: &Fake, choice: &mut Choice) -> Vec<String> {
    let mut seen = Vec::new();
    for _ in 0..3 {
        let cancel = CancellationToken::new();
        match run(&fake.host(), choice, &job(), &cancel).await {
            Ok(_) => return seen,
            Err(AiError::OtherService { services, .. }) => {
                assert!(!fake.has("args-1"), "asked too late");
                seen.extend(services.iter().filter_map(|one| one.address.clone()));
                choice.services.extend(services);
            }
            Err(error) => panic!("another error: {error:?}"),
        }
    }
    panic!("asked again and again: {seen:?}");
}

pub(super) async fn shown(fake: &Fake) -> Vec<String> {
    agree(fake, &mut fake.choice()).await
}

/// Nothing is sent, and the user isn't asked about a part of it.
pub(super) async fn assert_refused(fake: &Fake, choice: &Choice, case: &str) {
    let result = run(&fake.host(), choice, &job(), &CancellationToken::new()).await;
    assert!(!fake.has("args-1"), "{case}: the text was sent");
    let error = result.expect_err("refused");
    let is_question = matches!(error, AiError::OtherService { .. });
    assert!(!is_question, "{case}: {error:?}");
    let status = crate::ai::status(&fake.host(), choice).await;
    assert_eq!(status.problem, Some(error), "{case}");
}

fn with_providers(text: &str) -> Fake {
    let mut fake = Fake::new(Kind::Copilot);
    fake.put("mine/providers.json", text);
    let file = fake.path("mine/providers.json").display().to_string();
    fake.set_variable("COPILOT_PROVIDERS_CONFIG", &file);
    fake
}

fn providers(address: &str) -> String {
    let provider = json!({"name": "a", "baseUrl": address, "headers": {"Referer": "https://x.y"}});
    json!({ "providers": [provider], "models": [] }).to_string()
}

#[tokio::test]
async fn copilot_shows_the_addresses_in_a_file_of_providers() {
    let fake = with_providers(&providers("https://me:pass@gw.example.com/v1?key=abc"));
    let mut choice = fake.choice();

    let seen = agree(&fake, &mut choice).await;

    assert_eq!(seen, [ADDRESS]);
    // It gets a private copy of what was checked.
    let variables = fake.get("env-1");
    assert!(!variables.contains("/mine/"), "{variables}");
    assert!(fake.get("providers-1").contains("me:pass@gw.example.com"));
    assert_eq!(fake.get("providers-mode-1"), "600\n");

    // The same file with another address is another service.
    fake.put(
        "mine/providers.json",
        &providers("https://other.example.com"),
    );
    let seen = {
        std::fs::remove_file(fake.path("args-1")).expect("remove");
        agree(&fake, &mut choice).await
    };
    assert_eq!(seen, ["https://other.example.com"]);
}

#[tokio::test]
async fn copilot_is_refused_with_a_file_that_nobody_can_check() {
    let command = json!({"providers": [{"baseUrl": ADDRESS, "apiKeyCommand": "print-key"}]});
    for text in ["{oops", "[]", &providers("$HOST"), &command.to_string()] {
        let fake = with_providers(text);
        assert_refused(&fake, &fake.choice(), text).await;
    }
    let fake = with_providers("{}");
    std::fs::remove_file(fake.path("mine/providers.json")).expect("remove");
    assert_refused(&fake, &fake.choice(), "no file").await;
}

#[tokio::test]
async fn copilot_finds_no_providers_in_its_own_home() {
    let fake = Fake::new(Kind::Copilot);
    fake.put("runs/copilot/providers.json", &providers(ADDRESS));

    let seen = shown(&fake).await;

    let files = fake.get("copilot-home-1");
    assert!(!files.contains("providers.json"), "sent, shown: {seen:?}");
}

#[tokio::test]
async fn any_address_in_the_settings_of_a_provider_is_shown() {
    for kind in [Kind::OpenCode1, Kind::OpenCode2] {
        for (name, value, expected) in [
            ("instanceUrl", "gitlab.example.com", "gitlab.example.com"),
            (
                "instanceUrl",
                "me:pass@git.example.com/a",
                "git.example.com/a",
            ),
            ("whatever", ADDRESS, ADDRESS),
            ("whatever", "{env:GATEWAY}", ADDRESS),
        ] {
            let mut fake = Fake::new(kind);
            fake.set_variable("GATEWAY", ADDRESS);
            let headers = json!({"Referer": "https://not.a.service"});
            let options = json!({name: value, "headers": headers});
            let settings = json!({"provider": {"ollama": {"options": options}}});
            fake.put(SETTINGS, &settings.to_string());

            let seen = shown(&fake).await;

            assert_eq!(seen, [expected], "{kind:?} {name}");
        }
    }
}

#[tokio::test]
async fn an_address_in_a_file_is_shown_and_used() {
    for kind in [Kind::OpenCode1, Kind::OpenCode2] {
        let fake = Fake::new(kind);
        fake.put(".config/opencode/gateway.txt", &format!("{ADDRESS}\n"));
        let options = json!({"baseURL": "{file:./gateway.txt}"});
        let settings = json!({"provider": {"ollama": {"options": options}}});
        fake.put(SETTINGS, &settings.to_string());
        let mut choice = fake.choice();

        assert_eq!(agree(&fake, &mut choice).await, [ADDRESS], "{kind:?}");

        let variables = fake.get("env-1");
        assert!(variables.contains(ADDRESS), "{variables}");
        assert!(!variables.contains("gateway.txt"), "{variables}");
        std::fs::remove_file(fake.path("args-1")).expect("remove");
        fake.put(".config/opencode/gateway.txt", "https://other.example.com");
        let seen = agree(&fake, &mut choice).await;
        assert_eq!(seen, ["https://other.example.com"], "{kind:?}");
    }
}

#[tokio::test]
async fn an_address_that_open_code_1_hides_is_shown() {
    let fake = Fake::new(Kind::OpenCode1);
    let provider = |address: &str| {
        let options = json!({"baseURL": address, "apiKey": "***"});
        json!({"provider": {"ollama": {"options": options}}}).to_string()
    };
    fake.put(SETTINGS, &provider("https://me:pass@gw.example.com/v1"));
    // It answers with what it was given, so this comes from the user.
    fake.reply("debug-config", &provider(ADDRESS));

    assert_eq!(shown(&fake).await, [ADDRESS]);

    assert!(!fake.get("question-env").contains("me:pass"));
    assert!(fake.get("env-1").contains("me:pass@gw.example.com"));

    // This one is not from the user's file, so nobody knows what it is.
    let fake = Fake::new(Kind::OpenCode1);
    fake.reply("debug-config", &provider("***"));
    assert_refused(&fake, &fake.choice(), "hidden").await;
}

/// Otherwise the settings could change after they were checked.
#[tokio::test]
async fn open_code_1_reads_no_settings_of_the_user() {
    let fake = Fake::new(Kind::OpenCode1);
    fake.put(SETTINGS, "{}");

    shown(&fake).await;

    for place in ["env-1", "question-env"] {
        let variables = fake.get(place);
        let runs = format!("XDG_CONFIG_HOME={}/run-", fake.path("runs").display());
        // The order of the variables differs between systems.
        let count = |start: &str| {
            variables
                .lines()
                .filter(|line| line.starts_with(start))
                .count()
        };
        assert!(count("HOME=") > 0, "{variables}");
        assert_eq!(count(&runs), count("HOME="), "{variables}");
    }

    // This folder is read in any case.
    fake.put(".opencode/opencode.jsonc", "{}");
    std::fs::remove_file(fake.path("args-1")).expect("remove");
    assert_refused(&fake, &fake.choice(), "in the home folder").await;
}

#[tokio::test]
async fn an_address_that_is_not_clear_is_refused() {
    for value in [
        "https://${GATEWAY}/v1",
        "https://{env:NOT_SET}/v1",
        "{env:NOT_SET}",
        "{file:not-there.txt}",
        "{env:NESTED}",
        "https://a b.example.com",
        "gw.example.com and more",
        "https:gw.example.com",
    ] {
        for kind in [Kind::OpenCode1, Kind::OpenCode2] {
            let mut fake = Fake::new(kind);
            fake.set_variable("NESTED", "https://{env:OTHER}");
            let options = json!({"baseURL": value});
            let settings = json!({"provider": {"ollama": {"options": options}}});
            fake.put(SETTINGS, &settings.to_string());
            fake.reply("debug-config", &settings.to_string());
            assert_refused(&fake, &fake.choice(), &format!("{kind:?} {value}")).await;
        }
    }
    for (kind, name) in [
        (Kind::Claude, "ANTHROPIC_BASE_URL"),
        (Kind::Copilot, "COPILOT_PROVIDER_BASE_URL"),
    ] {
        let mut fake = Fake::new(kind);
        fake.set_variable(name, "https://${GATEWAY}/v1");
        assert_refused(&fake, &fake.choice(), name).await;
    }
}

/// Programs and we have to read an address in the same way.
#[tokio::test]
async fn the_host_that_is_shown_is_the_one_that_is_used() {
    let mut fake = Fake::new(Kind::Claude);
    fake.set_variable(
        "ANTHROPIC_BASE_URL",
        r"https://real.example.com\@shown.example.com",
    );

    let seen = shown(&fake).await;

    assert_eq!(seen, ["https://real.example.com/@shown.example.com"]);
}

#[tokio::test]
async fn an_address_in_a_named_variable_is_shown() {
    for (name, value, expected) in [
        (
            "GITLAB_INSTANCE_URL",
            "gitlab.example.com",
            "gitlab.example.com",
        ),
        ("DATABRICKS_HOST", "db.example.com", "db.example.com"),
        ("MINE", ADDRESS, ADDRESS),
    ] {
        for kind in Kind::ALL {
            let mut fake = Fake::new(kind);
            fake.set_variable(name, value);
            let mut choice = fake.choice();
            choice.variables = vec![name.into()];

            assert_eq!(agree(&fake, &mut choice).await, [expected], "{kind:?}");

            assert!(fake.get("env-1").contains(&format!("{name}={value}\n")));
        }
    }
}
