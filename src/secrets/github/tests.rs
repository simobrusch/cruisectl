use super::*;

const TOKEN: &str = "made-up \"token\"";

fn found(stored: Option<Secret>, variable: Option<&'static str>) -> String {
    let env = |_: &str| variable.map(String::from);
    match token_for("github.com", Ok(stored), &env).expect("should read") {
        GitHubToken::Found(token) => token.expose().into(),
        GitHubToken::Foreign => "foreign".into(),
        GitHubToken::Missing => "missing".into(),
    }
}

fn stored(host: &str) -> Secret {
    entry(host, &Secret::new(TOKEN))
}

#[test]
fn a_token_comes_back_for_its_host() {
    assert_eq!(found(Some(stored("github.com")), Some("env-token")), TOKEN);
    assert_eq!(found(Some(stored("GitHub.com")), None), TOKEN);
    assert_eq!(found(None, Some("env-token")), "env-token");
    assert_eq!(found(None, None), "missing");
}

#[test]
fn a_token_of_another_host_is_not_handed_out() {
    for host in ["example.ghe.com", "github.com.example.net", ""] {
        assert_eq!(found(Some(stored(host)), None), "foreign");
        assert_eq!(found(Some(stored(host)), Some("env-token")), "env-token");
    }
    for odd in ["bare-token", "{}", "[]", "\"text\"", "{\"token\":\"x\"}"] {
        assert_eq!(found(Some(Secret::new(odd)), None), "foreign", "{odd}");
    }
}

#[test]
fn the_buffer_of_an_entry_never_grows() {
    for token in ["made-up-token", &"\u{1}".repeat(500), &"ü\"\\".repeat(500)] {
        let entry = Entry {
            host: "github.com".into(),
            token: token.into(),
        };
        let room = Vec::<u8>::with_capacity(room(&entry)).capacity();

        assert_eq!(written(&entry).capacity(), room);
    }
}
