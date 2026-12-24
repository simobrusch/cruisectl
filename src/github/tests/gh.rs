//! How `gh` is asked, with a script in its place. It really runs, so time does
//! too.

use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use tempfile::TempDir;
use tokio::time::sleep;

use super::Gh;
use crate::github::gh::NoLogin;
use crate::secrets::Secret;

/// Hands out its lines one by one, and the last one again and again.
const LINES: &str = r#"
echo "$@" >> calls
call=$(wc -l < calls)
last=$(wc -l < lines)
[ "$call" -gt "$last" ] && call=$last
sed -n "${call}p" lines
"#;

pub(super) struct Script {
    folder: TempDir,
}

impl Script {
    pub fn new(text: &str) -> Self {
        let folder = TempDir::new().expect("temp dir");
        let start = format!("cd {}\n{text}", folder.path().display());
        fs::write(folder.path().join("gh"), start).expect("should write");
        Self { folder }
    }

    /// Prints these lines, one per call.
    pub fn with_lines(lines: &[&str]) -> Self {
        let script = Self::new(LINES);
        let lines = lines.join("\n") + "\n";
        fs::write(script.path("lines"), lines).expect("should write");
        script
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.folder.path().join(name)
    }

    pub fn gh(&self) -> Gh {
        // A shell reads the script, since a file that was just written can't
        // always be started.
        Gh::of(vec!["/bin/sh".into(), self.path("gh").into()])
    }

    /// What `gh` was asked, call by call.
    pub fn calls(&self) -> Vec<String> {
        let calls = fs::read_to_string(self.path("calls")).unwrap_or_default();
        calls.lines().map(String::from).collect()
    }

    async fn wait_for(&self, name: &str) {
        let begin = Instant::now();
        while !self.path(name).exists() {
            assert!(
                begin.elapsed() < Duration::from_secs(20),
                "{name} is missing"
            );
            sleep(Duration::from_millis(20)).await;
        }
    }
}

/// Asks without an end of its own.
async fn login(gh: &Gh, host: &str, user: Option<&str>) -> Result<Secret, NoLogin> {
    let latest = tokio::time::Instant::now() + Duration::from_secs(600);
    gh.login(host, user, latest).await
}

/// Runs until somebody allows it to end.
const STUCK: &str = "
echo x >> calls
touch started
while [ ! -e go ]; do sleep 0.02; done
echo made-up-login
touch done
";

#[tokio::test]
async fn gh_is_asked_for_a_host_and_a_person() {
    let script = Script::with_lines(&["one", "two"]);
    let gh = script.gh();

    let first = login(&gh, "github.com", None).await.expect("a login");
    let second = login(&gh, "shop.ghe.com", Some("alex")).await;

    assert_eq!(first.expose(), "one");
    assert_eq!(second.expect("a login").expose(), "two");
    let calls = [
        "auth token --hostname github.com",
        "auth token --hostname shop.ghe.com --user alex",
    ];
    assert_eq!(script.calls(), calls);
}

#[tokio::test]
async fn gh_is_never_killed() {
    let script = Script::new(STUCK);
    let gh = script.gh().waiting(Duration::from_millis(300));

    let late = login(&gh, "github.com", None).await;
    script.wait_for("started").await;
    // Whoever gives up on the question doesn't stop it either.
    drop(tokio::time::timeout(Duration::from_millis(20), login(&gh, "github.com", None)).await);
    let again = login(&gh, "github.com", None).await;

    assert_eq!(late.err(), Some(NoLogin::Waits));
    assert_eq!(again.err(), Some(NoLogin::Waits));
    assert_eq!(script.calls().len(), 1, "one call at a time");
    fs::write(script.path("go"), "").expect("should write");
    script.wait_for("done").await;
    // Now that the keyring is open, the next question is answered.
    let gh = gh.waiting(Duration::from_secs(20));
    let login = login(&gh, "github.com", None).await;
    assert_eq!(login.expect("a login").expose(), "made-up-login");
    assert_eq!(script.calls().len(), 2);
}

#[tokio::test]
async fn a_gh_without_a_login_is_told_from_a_missing_one() {
    let none = Script::new("echo 'no oauth token found: made-up-login' >&2; exit 1");
    let odd = Script::new("echo; echo");
    let several = Script::new("echo one two");

    let expired = Script::new("echo 'the token for github.com has expired' >&2; exit 1");
    let old = Script::new("echo 'unknown flag: --user' >&2; exit 1");
    let silent = Script::new("exit 1");
    let killed = Script::new("kill -9 $$");

    let answer = login(&none.gh(), "github.com", None).await;
    assert_eq!(answer.err(), Some(NoLogin::Nobody));
    let answer = login(&expired.gh(), "github.com", None).await;
    assert_eq!(answer.err(), Some(NoLogin::Expired));
    for odd in [odd, several, old, silent, killed] {
        let answer = login(&odd.gh(), "github.com", None).await;
        assert_eq!(answer.err(), Some(NoLogin::Odd));
    }
    let answer = login(&super::no_gh(), "github.com", None).await;
    assert_eq!(answer.err(), Some(NoLogin::NotInstalled));
}
