use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, mpsc};

use super::*;
use crate::cli::Service;

fn env(pairs: &'static [(&str, &str)]) -> impl Fn(&str) -> Option<String> {
    move |name| {
        let found = pairs.iter().find(|(key, _)| *key == name);
        found.map(|(_, value)| (*value).to_string())
    }
}

fn read(store: &MemoryStore, service: Service, env: &dyn Fn(&str) -> Option<String>) -> String {
    let found = choose(store.get(service), service, env).expect("should read");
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

    let found = choose(
        MemoryStore::default().get(Service::Jira),
        Service::Jira,
        &empty,
    )
    .expect("should read");

    assert!(found.is_none());
}

#[test]
fn without_a_keyring_the_variable_still_works() {
    let store = MemoryStore::broken();
    let env = env(&[("CRUISECTL_GITHUB_TOKEN", "github-env")]);

    assert_eq!(read(&store, Service::Github, &env), "github-env");
    assert!(choose(store.get(Service::Jira), Service::Jira, &env).is_err());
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
    tokens: Mutex<HashMap<&'static str, String>>,
    broken: AtomicBool,
}

impl MemoryStore {
    pub(crate) fn broken() -> Self {
        Self {
            broken: true.into(),
            ..Self::default()
        }
    }

    /// From now on, it can't be reached.
    pub(crate) fn break_down(&self) {
        self.broken.store(true, Ordering::Relaxed);
    }

    fn tokens(&self) -> std::sync::MutexGuard<'_, HashMap<&'static str, String>> {
        self.tokens.lock().expect("lock")
    }

    fn check(&self) -> Result<(), SecretError> {
        if self.broken.load(Ordering::Relaxed) {
            return Err(SecretError::Unreachable);
        }
        Ok(())
    }
}

impl SecretStore for MemoryStore {
    fn get(&self, service: Service) -> Result<Option<Secret>, SecretError> {
        self.check()?;
        let found = self.tokens().get(variable(service)).cloned();
        Ok(found.map(|token| Secret::new(&token)))
    }

    fn set(&self, service: Service, secret: &Secret) -> Result<(), SecretError> {
        self.check()?;
        let token = secret.expose().to_string();
        self.tokens().insert(variable(service), token);
        Ok(())
    }

    fn delete(&self, service: Service) -> Result<bool, SecretError> {
        self.check()?;
        Ok(self.tokens().remove(variable(service)).is_some())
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

    let found = choose(
        MemoryStore::default().get(Service::Jira),
        Service::Jira,
        &env,
    )
    .expect("should read");

    assert!(found.is_none());
    assert!(
        choose(
            MemoryStore::broken().get(Service::Jira),
            Service::Jira,
            &env
        )
        .is_err()
    );
}

#[test]
fn a_keyring_error_says_what_to_do() {
    assert_eq!(
        SecretError::Unreachable.to_string(),
        "Could not reach your keyring. Start or unlock your keyring and try again."
    );
    assert_eq!(
        SecretError::TooSlow.to_string(),
        "Your keyring didn't answer in 10 seconds. Unlock it and try again."
    );
}

/// A keyring that waits until its owner is back, and notes who asks.
pub(crate) struct Locked {
    asked: mpsc::Sender<Service>,
    unlocked: Mutex<mpsc::Receiver<&'static str>>,
}

impl Locked {
    /// The second one hears of each question, the third one unlocks.
    pub(crate) fn new() -> (Self, mpsc::Receiver<Service>, mpsc::Sender<&'static str>) {
        let (asked, questions) = mpsc::channel();
        let (unlock, unlocked) = mpsc::channel();
        let unlocked = Mutex::new(unlocked);
        (Self { asked, unlocked }, questions, unlock)
    }

    fn wait(&self, service: Service) -> Result<&'static str, mpsc::RecvError> {
        // The test may have ended.
        let _ = self.asked.send(service);
        self.unlocked.lock().expect("lock").recv()
    }
}

impl SecretStore for Locked {
    fn get(&self, service: Service) -> Result<Option<Secret>, SecretError> {
        let token = self.wait(service);
        token
            .map(|token| Some(Secret::new(token)))
            .map_err(|_| SecretError::Unreachable)
    }

    fn set(&self, service: Service, _: &Secret) -> Result<(), SecretError> {
        let answer = self.wait(service);
        answer.map(|_| ()).map_err(|_| SecretError::Unreachable)
    }

    fn delete(&self, service: Service) -> Result<bool, SecretError> {
        let answer = self.wait(service);
        answer.map(|_| true).map_err(|_| SecretError::Unreachable)
    }
}

/// Waits for an answer of another thread, which the paused clock doesn't know.
async fn answered(reading: &Reading) {
    let mut answer = reading.answer.clone();
    answer.wait_for(Option::is_some).await.expect("an answer");
}

#[tokio::test(start_paused = true)]
async fn a_locked_keyring_is_asked_once_and_not_waited_for_forever() {
    let (keyring, questions, unlock) = Locked::new();
    let before = Instant::now();
    let reading = Reading::start(Arc::new(keyring), Service::Jira);

    let first = reading.answer().await;
    let waited = before.elapsed();
    let second = reading.answer().await;

    assert_eq!(first.err(), Some(SecretError::TooSlow));
    assert_eq!(waited, Duration::from_secs(10));
    assert_eq!(second.err(), Some(SecretError::TooSlow));
    assert!(!reading.found_nothing(), "it may still answer");
    assert_eq!(before.elapsed(), waited, "the second one doesn't wait");
    unlock.send("late-token").expect("send");
    answered(&reading).await;
    let token = reading.answer().await.expect("an answer").expect("a token");
    assert_eq!(token.expose(), "late-token");
    assert_eq!(questions.iter().collect::<Vec<_>>(), [Service::Jira]);
}

#[tokio::test]
async fn an_answer_without_a_token_is_final() {
    for store in [MemoryStore::default(), MemoryStore::broken()] {
        let reading = Reading::start(Arc::new(store), Service::Jira);

        let answer = reading.answer().await;

        assert!(!matches!(answer, Ok(Some(_))));
        assert!(reading.found_nothing());
    }
}

/// What is left in memory could end up in a crash dump.
#[test]
fn a_token_is_wiped_in_the_end() {
    fn is_wiped<T: zeroize::ZeroizeOnDrop>(_: &T) {}

    is_wiped(&Secret::new("made-up-token").0);
}
