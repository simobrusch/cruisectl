use std::cell::RefCell;
use std::collections::HashMap;

use super::*;
use crate::cli::Service;

fn env(pairs: &'static [(&str, &str)]) -> impl Fn(&str) -> Option<String> {
    move |name| {
        let found = pairs.iter().find(|(key, _)| *key == name);
        found.map(|(_, value)| (*value).to_string())
    }
}

fn read(store: &MemoryStore, service: Service, env: &dyn Fn(&str) -> Option<String>) -> String {
    let found = lookup(store, service, env).expect("should read");
    found.map_or_else(String::new, |secret| secret.expose().to_string())
}

#[test]
fn the_keyring_comes_first() {
    let store = MemoryStore::default();
    store
        .set(Service::Jira, &Secret::new("from-keyring"))
        .expect("set");
    let env = env(&[("CRUISECTL_JIRA_TOKEN", "from-env")]);

    assert_eq!(read(&store, Service::Jira, &env), "from-keyring");
}

#[test]
fn each_service_has_its_own_variable() {
    let store = MemoryStore::default();
    let env = env(&[
        ("CRUISECTL_JIRA_TOKEN", "jira-env"),
        ("CRUISECTL_GITHUB_TOKEN", "github-env"),
    ]);

    assert_eq!(read(&store, Service::Jira, &env), "jira-env");
    assert_eq!(read(&store, Service::Github, &env), "github-env");
}

#[test]
fn no_token_anywhere_is_not_an_error() {
    let empty = env(&[("CRUISECTL_JIRA_TOKEN", "")]);

    let found = lookup(&MemoryStore::default(), Service::Jira, &empty).expect("should read");

    assert!(found.is_none());
}

#[test]
fn without_a_keyring_the_variable_still_works() {
    let store = MemoryStore::broken();
    let env = env(&[("CRUISECTL_GITHUB_TOKEN", "github-env")]);

    assert_eq!(read(&store, Service::Github, &env), "github-env");
    assert!(lookup(&store, Service::Jira, &env).is_err());
}

#[test]
fn a_secret_is_never_shown() {
    let secret = Secret::new("made-up-token");

    assert_eq!(format!("{secret:?}"), "***");
    assert_eq!(format!("{:?}", Some(secret)), "Some(***)");
}

#[test]
fn redact_replaces_every_occurrence() {
    let secrets = [Secret::new("abc123"), Secret::new("zzz")];

    let text = redact("abc123 and abc123, then zzz", &secrets);

    assert_eq!(text, "*** and ***, then ***");
}

#[test]
fn redact_leaves_no_part_of_overlapping_secrets() {
    let secrets = [
        Secret::new("abc"),
        Secret::new("abcdef"),
        Secret::new("efgh"),
    ];

    assert_eq!(redact("x abcdefgh y", &secrets), "x *** y");
    assert_eq!(redact("aaaa", &[Secret::new("aaa")]), "***");
    assert_eq!(
        redact("zürich: ü-token", &[Secret::new("ü-token")]),
        "zürich: ***"
    );
}

#[test]
fn redact_finds_base64_with_and_without_its_end() {
    let forms = encoded_forms(&Secret::new("token"));

    assert_eq!(redact("a dG9rZW4= b dG9rZW4 c", &forms), "a ***= b *** c");
}

#[test]
fn redact_finds_the_form_for_addresses() {
    let forms = encoded_forms(&Secret::new("a/b=c+ü"));

    assert_eq!(redact("x a%2Fb%3Dc%2B%C3%BC y", &forms), "x *** y");
    assert_eq!(redact("x a%2fb%3dc%2b%c3%bc y", &forms), "x *** y");
}

/// As in a login whose email we don't know.
#[test]
fn redact_finds_a_token_inside_of_other_base64() {
    let forms = encoded_forms(&Secret::new("made-up-token"));

    for before in ["", "a", "al", "ale", "alex@example.com:"] {
        let text = BASE64_STANDARD_NO_PAD.encode(format!("{before}made-up-token"));
        let hidden = redact(&text, &forms);
        // The first character may also belong to what is before.
        let left = hidden.replace("***", "").len();
        assert!(left <= before.len() * 4 / 3 + 1, "{hidden}");
        assert!(hidden.ends_with("***"), "{hidden}");
    }
}

#[test]
fn redact_hides_the_start_of_a_secret_at_a_cut() {
    let secrets = [Secret::new("made-up"), Secret::new("up-token")];

    assert_eq!(redact_cut("a made", &secrets), "a ***");
    assert_eq!(redact_cut("a made-up-tok", &secrets), "a ***");
    assert_eq!(redact_cut("a made b", &secrets), "a made b");
    assert_eq!(redact("a made", &secrets), "a made");
}

#[test]
fn redact_ignores_empty_secrets() {
    assert_eq!(redact("plain text", &[Secret::new("")]), "plain text");
    assert_eq!(redact("plain text", &[]), "plain text");
}

/// A keyring that lives in memory, or one that cannot be reached.
#[derive(Default)]
pub(crate) struct MemoryStore {
    tokens: RefCell<HashMap<&'static str, String>>,
    broken: bool,
}

impl MemoryStore {
    pub(crate) fn broken() -> Self {
        Self {
            broken: true,
            ..Self::default()
        }
    }

    fn check(&self) -> Result<(), SecretError> {
        if self.broken {
            return Err(SecretError);
        }
        Ok(())
    }
}

impl SecretStore for MemoryStore {
    fn get(&self, service: Service) -> Result<Option<Secret>, SecretError> {
        self.check()?;
        let found = self.tokens.borrow().get(variable(service)).cloned();
        Ok(found.map(|token| Secret::new(&token)))
    }

    fn set(&self, service: Service, secret: &Secret) -> Result<(), SecretError> {
        self.check()?;
        let token = secret.expose().to_string();
        self.tokens.borrow_mut().insert(variable(service), token);
        Ok(())
    }

    fn delete(&self, service: Service) -> Result<bool, SecretError> {
        self.check()?;
        Ok(self.tokens.borrow_mut().remove(variable(service)).is_some())
    }
}

#[test]
fn a_token_from_the_environment_is_trimmed() {
    let env = env(&[("CRUISECTL_JIRA_TOKEN", "  jira-env\n")]);

    assert_eq!(
        read(&MemoryStore::default(), Service::Jira, &env),
        "jira-env"
    );
}

#[test]
fn a_blank_variable_counts_as_not_set() {
    let env = env(&[("CRUISECTL_JIRA_TOKEN", " \t\n")]);

    let found = lookup(&MemoryStore::default(), Service::Jira, &env).expect("should read");

    assert!(found.is_none());
    assert!(lookup(&MemoryStore::broken(), Service::Jira, &env).is_err());
}

#[test]
fn a_keyring_error_says_what_to_do() {
    assert_eq!(
        SecretError.to_string(),
        "Could not reach your keyring. Start or unlock your keyring and try again."
    );
}
