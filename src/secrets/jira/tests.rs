use super::*;

fn account(site: &str, email: &str) -> JiraConfig {
    JiraConfig {
        site: site.into(),
        email: email.into(),
        board: None,
    }
}

fn mine() -> JiraConfig {
    account("example.atlassian.net", "alex@example.com")
}

/// The source and the token.
fn found(stored: Option<Secret>, variable: Option<&'static str>) -> String {
    let env = |_: &str| variable.map(String::from);
    match token_for(&mine(), Ok(stored), &env).expect("should read") {
        JiraToken::Stored(token) => format!("stored {}", token.expose()),
        JiraToken::Variable(token) => format!("variable {}", token.expose()),
        JiraToken::Foreign => "foreign".into(),
        JiraToken::Missing => "missing".into(),
    }
}

fn stored(jira: &JiraConfig) -> Secret {
    entry(jira, &Secret::new("made-up \"token\""))
}

#[test]
fn a_token_comes_back_for_its_account() {
    assert_eq!(
        found(Some(stored(&mine())), None),
        "stored made-up \"token\""
    );
    // Jira doesn't care either.
    let same = account("Example.atlassian.net", "Alex@Example.com");
    assert_eq!(found(Some(stored(&same)), None), "stored made-up \"token\"");
}

#[test]
fn a_token_of_another_account_is_not_handed_out() {
    let others = [
        account("other.atlassian.net", "alex@example.com"),
        account("example.atlassian.net", "sam@example.com"),
    ];
    for other in others {
        assert_eq!(found(Some(stored(&other)), None), "foreign");
        assert_eq!(
            found(Some(stored(&other)), Some("env-token")),
            "variable env-token"
        );
    }
}

/// Nobody knows where such a token belongs.
#[test]
fn an_entry_of_another_form_belongs_to_nobody() {
    for odd in ["bare-token", "{}", "[]", "\"text\"", "{\"token\":\"x\"}"] {
        assert_eq!(found(Some(Secret::new(odd)), None), "foreign", "{odd}");
    }
}

#[test]
fn the_keyring_goes_before_the_variable() {
    let both = found(Some(stored(&mine())), Some("env-token"));

    assert_eq!(both, "stored made-up \"token\"");
    assert_eq!(found(None, Some("env-token")), "variable env-token");
    assert_eq!(found(None, None), "missing");
}

#[test]
fn the_buffer_of_an_entry_never_grows() {
    for token in ["made-up-token", &"\u{1}".repeat(500), &"ü\"\\".repeat(500)] {
        let entry = Entry {
            site: "\"".repeat(60).into(),
            email: "alex@example.com".into(),
            token: token.into(),
        };
        let room = Vec::<u8>::with_capacity(room(&entry)).capacity();

        assert_eq!(written(&entry).capacity(), room);
    }
}
