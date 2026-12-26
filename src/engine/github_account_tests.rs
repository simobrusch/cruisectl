use std::fs;
use std::os::unix::fs::symlink;
use std::path::PathBuf;
use std::sync::Mutex as StdMutex;
use std::time::{Duration, Instant};

use serde_json::json;
use tempfile::TempDir;

use super::*;
use crate::domain::PrId;
use crate::domain::samples::deeds;
use crate::engine::blocking::tests::{HANGS, hang, slow_down};
use crate::engine::settings_file::SOON;
use crate::github::fake::{API, Data, Fake, Reply};
use crate::github::tests::{no_gh, node, web};
use crate::github::{Gh, connect_as};
use crate::secrets::SecretStore;
use crate::secrets::github::entry;
use crate::secrets::tests::MemoryStore;

pub(in crate::engine) const TOKEN: &str = "ghp_made-up-by-alex";
const ALEX: &str = "101";

/// From where a login should come, and as whom.
type Asked = (TokenFrom, Option<String>);

pub(in crate::engine) struct World {
    folder: TempDir,
    pub(in crate::engine) fake: Arc<Fake>,
    store: Arc<MemoryStore>,
    hidden: Hidden,
    /// How long the engine waits for the settings.
    soon: Duration,
    logins: Arc<StdMutex<Vec<Asked>>>,
    gh: Gh,
}

impl World {
    /// A profile with one repo, and with a token that works.
    pub(in crate::engine) fn new() -> Self {
        let fake = Fake::start();
        let empty = json!({"repository": {
            "viewerPermission": "WRITE",
            "defaultBranchRef": {"name": "main"},
            "pullRequests": {"pageInfo": {"hasNextPage": false, "endCursor": null}, "nodes": []},
        }});
        let mut data = Data::default().person(TOKEN, 101, "alex");
        data.actions.open("/repos/shop/pay");
        fake.hold(data.query("OpenPrs", Reply::graph(&empty, &[])));
        let world = Self {
            folder: TempDir::new().expect("temp dir"),
            fake: Arc::new(fake),
            store: Arc::default(),
            hidden: Hidden::default(),
            soon: Duration::from_secs(2),
            logins: Arc::default(),
            gh: no_gh(),
        };
        world.write("", &["shop/pay"]);
        world.save(TOKEN);
        world
    }

    fn settings(&self) -> PathBuf {
        self.folder.path().join("work.toml")
    }

    /// Settings with these repos, whose folders have no remote.
    pub(in crate::engine) fn write(&self, github: &str, repos: &[&str]) {
        let mut text = format!("[github]\n{github}\n");
        for repo in repos {
            let folder = self.folder.path().join(repo.replace('/', "-"));
            fs::create_dir_all(&folder).expect("create");
            let folder = folder.display();
            let lines = [
                "[[repos]]",
                &format!("path = \"{folder}\""),
                &format!("github = \"{repo}\"\n"),
            ];
            text += &lines.join("\n");
        }
        fs::write(self.settings(), text).expect("write");
    }

    /// Adds this line to the last repo of the settings.
    pub(in crate::engine) fn add(&self, line: &str) {
        let text = fs::read_to_string(self.settings()).expect("settings");
        fs::write(self.settings(), format!("{text}{line}\n")).expect("write");
    }

    /// From now on, `gh` has this token. The answer is the script in its place.
    fn with_gh(&mut self, token: &str) -> PathBuf {
        let script = self.folder.path().join("gh");
        fs::write(&script, format!("echo {token}")).expect("write");
        let program = self.program();
        if !program.exists() {
            symlink("/bin/sh", &program).expect("link");
        }
        self.gh = Gh::of(vec![program.into(), script.clone().into()]);
        script
    }

    /// Without it, `gh` isn't installed any more.
    fn program(&self) -> PathBuf {
        self.folder.path().join("sh")
    }

    /// What was sent to these paths.
    fn asked(&self, path: &str) -> usize {
        let seen = self.fake.seen();
        seen.iter().filter(|seen| seen.url.path() == path).count()
    }

    /// Whether the last question wants the names of teams.
    fn asks_for_teams(&self) -> bool {
        let seen = self.fake.seen();
        let question = seen.iter().rfind(|seen| seen.url.path() == "/graphql");
        let question = question.expect("a question").json();
        let question = question["query"].as_str().expect("a text");
        question.contains("on Team {")
    }

    fn save(&self, token: &str) {
        let saved = self
            .store
            .set(Service::Github, &entry("github.com", &Secret::new(token)));
        saved.expect("should save");
    }

    pub(in crate::engine) fn account(&self) -> GitHubAccount {
        self.account_with(self.store.clone())
    }

    fn account_with(&self, store: Arc<dyn SecretStore>) -> GitHubAccount {
        let gh = self.gh.clone();
        let (fake, logins) = (self.fake.clone(), self.logins.clone());
        GitHubAccount::new(GitHubAccess {
            settings: SettingsFile::new(self.settings(), " --profile work").waiting(self.soon),
            flags: " --profile work".into(),
            store,
            env: Box::new(|_| None),
            connect: Box::new(move |wanted| {
                let login = (wanted.from, wanted.user.clone());
                logins.lock().expect("lock").push(login);
                let (fake, gh) = (fake.clone(), gh.clone());
                Box::pin(async move { connect_as(web(&fake), &gh, wanted).await })
            }),
            hidden: self.hidden.clone(),
        })
    }

    fn logins(&self) -> usize {
        self.logins.lock().expect("lock").len()
    }
}

fn whole() -> GitHubAsk {
    GitHubAsk {
        whole: true,
        ..GitHubAsk::default()
    }
}

async fn repos(account: &GitHubAccount) -> Result<Vec<String>, PortError> {
    let fetched = account.fetch(&whole()).await?;
    let repos = fetched.data.expect("data").repos.into_iter();
    Ok(repos.map(|repo| repo.id).collect())
}

async fn problems(account: &GitHubAccount, ask: &GitHubAsk) -> Vec<String> {
    account.fetch(ask).await.expect("an answer").problems
}

async fn problem(account: &GitHubAccount) -> String {
    repos(account).await.expect_err("fails").to_string()
}

#[tokio::test]
async fn the_repos_of_the_settings_are_read() {
    let world = World::new();
    let account = world.account();

    assert_eq!(repos(&account).await, Ok(vec!["shop/pay".to_string()]));
    let me = account.fetch(&whole()).await.expect("data").data;
    assert_eq!(
        me.and_then(|data| data.me).map(|me| me.name).as_deref(),
        Some("alex")
    );
    assert_eq!(world.logins(), 1, "the connection stays");
}

#[tokio::test]
async fn a_repo_is_named_by_the_settings_or_by_its_remote() {
    let world = World::new();
    let folder = world.folder.path();
    let git = |name: &str, url: &str| {
        let git = folder.join(name).join(".git");
        fs::create_dir_all(&git).expect("create");
        let config = format!("[remote \"origin\"]\n\turl = {url}\n");
        fs::write(git.join("config"), config).expect("write");
        format!("[[repos]]\npath = \"{}\"\n", folder.join(name).display())
    };
    let settings = [
        git("web", "git@github.com:shop/web.git"),
        git("web-again", "https://github.com/Shop/Web"),
        git("mirror", "git@github.com:alex/mirror.git") + "github = \"shop/api\"\n",
        git("elsewhere", "git@gitlab.com:shop/other.git"),
    ];
    let config = Config::parse(&settings.concat(), None).expect("fine");

    assert_eq!(repos_on_github(&config), ["shop/web", "shop/api"]);
}

#[tokio::test]
async fn a_quick_environment_belongs_to_the_repo_that_names_it() {
    let world = World::new();
    world.write("", &["shop/web", "shop/pay"]);
    world.add("quick_environments = [\"staging\"]");
    let account = world.account();

    assert_eq!(account.quick_environments("shop/web"), [""; 0]);
    assert_eq!(account.quick_environments("shop/pay"), ["staging"]);
    assert_eq!(account.quick_environments("shop/other"), [""; 0]);
}

/// Nobody has to say that the settings are other ones now.
#[tokio::test]
async fn an_environment_is_quick_only_as_long_as_the_settings_say_so() {
    let world = World::new();
    let account = world.account();
    repos(&account).await.expect("a connection");
    let is_quick = || account.quick_environments("shop/pay") == ["staging"];
    let set = |github: &str| {
        world.write(github, &["shop/pay"]);
        world.add("quick_environments = [\"staging\"]");
    };
    assert!(!is_quick());

    set("");
    assert!(is_quick());
    world.write("", &["shop/pay"]);
    assert!(!is_quick(), "removed");

    set("");
    assert!(is_quick());
    world.add("quick_environments = [\"staging\"]");
    assert!(!is_quick(), "settings that can't be read");

    set("");
    assert!(is_quick());
    set("host = \"example.ghe.com\"");
    assert!(!is_quick(), "a repo with the same name elsewhere");

    set("");
    assert!(is_quick());
    fs::remove_file(world.settings()).expect("remove");
    assert!(!is_quick(), "no settings");
}

#[test]
fn two_folders_of_a_repo_have_to_agree_on_quick_environments() {
    let folders = TempDir::new().expect("temp dir");
    let quick = |lists: [&str; 2]| {
        let one = |(index, list): (usize, &str)| {
            let folder = folders.path().join(index.to_string());
            fs::create_dir_all(&folder).expect("create");
            let name = ["shop/pay", "Shop/Pay"][index];
            let folder = folder.display();
            format!("[[repos]]\npath = \"{folder}\"\ngithub = \"{name}\"\n{list}\n")
        };
        let text: String = lists.into_iter().enumerate().map(one).collect();
        quick_environments(&Config::parse(&text, None).expect("fine"), "shop/pay")
    };
    let both = "quick_environments = [\"staging\", \"test\"]";

    assert_eq!(quick([both, both]), ["staging", "test"]);
    assert_eq!(quick([both, "quick_environments = [\"test\"]"]), ["test"]);
    assert_eq!(quick([both, ""]), [""; 0]);
    assert_eq!(quick(["", both]), [""; 0]);
}

/// It can be on a disk that isn't plugged in. That must not make anything easier.
#[test]
fn a_missing_folder_still_has_a_say_on_quick_environments() {
    let folders = TempDir::new().expect("temp dir");
    let quick = |missing: &str| {
        let folder = folders.path().display();
        let text = format!(
            "[[repos]]\npath = \"{folder}\"\ngithub = \"shop/pay\"\n\
             quick_environments = [\"staging\", \"test\"]\n\
             [[repos]]\npath = \"{folder}/missing\"\n{missing}\n"
        );
        let config = Config::parse(&text, None).expect("fine");
        assert_eq!(repos_on_github(&config), ["shop/pay"]);
        quick_environments(&config, "shop/pay")
    };

    assert_eq!(quick("github = \"Shop/Pay\""), [""; 0]);
    let less = "github = \"shop/pay\"\nquick_environments = [\"test\"]";
    assert_eq!(quick(less), ["test"]);
    assert_eq!(quick("github = \"shop/web\""), ["staging", "test"]);
}

#[tokio::test]
async fn without_a_repo_on_github_nobody_logs_in() {
    let world = World::new();
    world.write("", &[]);
    let account = world.account();

    let error = problem(&account).await;
    assert!(
        error.contains("Add a repo that is on GitHub to your settings."),
        "{error}"
    );
    assert_eq!(world.logins(), 0);

    // Whoever adds one doesn't have to start anything again.
    world.write("", &["shop/web"]);
    assert_eq!(repos(&account).await, Ok(vec!["shop/web".to_string()]));
}

/// A profile must never act as somebody else.
#[tokio::test]
async fn the_wrong_gh_account_is_named() {
    let world = World::new();
    for login in ["", "login = \"own\"\n"] {
        world.write(&format!("user = \"lena\"\n{login}"), &["shop/pay"]);
        let account = world.account();

        let error = account.fetch(&whole()).await.expect_err("somebody else");

        assert!(matches!(error, PortError::Login { .. }), "{error:?}");
        let error = error.to_string();
        assert!(
            error.contains("belongs to alex") && error.contains("name lena"),
            "{error}"
        );
        let made = account.make(ALEX, &deeds()[0]).await;
        assert!(matches!(made, Err(PortError::NotSent(_))), "{made:?}");
    }
    let mut world = world;
    world.with_gh(TOKEN);
    for login in ["", "login = \"gh\"\n"] {
        world.write(&format!("user = \"lena\"\n{login}"), &["shop/pay"]);
        let error = problem(&world.account()).await;
        assert!(error.contains("belongs to alex"), "gh, {login}: {error}");
    }
    let is_question = |seen: &crate::github::fake::Seen| seen.url.path() == "/user";
    assert!(
        world.fake.seen().iter().all(is_question),
        "nothing else was asked"
    );
}

#[tokio::test]
async fn a_refused_login_is_tried_again_only_when_the_user_wants_to() {
    let world = World::new();
    world.save("ghp_expired");
    let account = world.account();
    let first = problem(&account).await;
    assert!(
        first.contains("cruisectl login github --profile work"),
        "{first}"
    );
    assert_eq!(problem(&account).await, first);
    assert_eq!(world.logins(), 1);

    world.save(TOKEN);
    account.try_login_again();

    assert!(repos(&account).await.is_ok());
    assert_eq!(world.logins(), 2);
}

/// Whoever is logged in can change while the engine runs.
#[tokio::test]
async fn a_login_that_ended_is_looked_for_anew() {
    let world = World::new();
    let account = world.account();
    repos(&account).await.expect("data");
    world.fake.edit(|data| {
        data.expire(TOKEN);
        data.let_in("ghp_made-up-new", 101, "alex");
    });
    world.save("ghp_made-up-new");
    assert!(repos(&account).await.is_err());

    account.try_login_again();

    assert!(repos(&account).await.is_ok());
}

/// The next sync looks for another login then.
#[tokio::test]
async fn a_look_at_one_pull_request_notices_that_the_login_ended() {
    let world = World::new();
    let account = world.account();
    repos(&account).await.expect("data");
    world.fake.edit(|data| {
        data.expire(TOKEN);
        data.let_in("ghp_made-up-new", 101, "alex");
    });
    world.save("ghp_made-up-new");
    let id = PrId {
        repo: "shop/pay".into(),
        number: 7,
    };
    let read = account.pr(&id).await;
    assert!(matches!(read, Err(PortError::Login { .. })), "{read:?}");

    account.try_login_again();

    assert!(repos(&account).await.is_ok());
    assert_eq!(world.logins(), 2);
}

#[tokio::test]
async fn a_new_login_is_used_at_once() {
    let world = World::new();
    let account = world.account();
    repos(&account).await.expect("data");
    world
        .fake
        .edit(|data| data.let_in("ghp_made-up-by-lena", 102, "lena"));
    world.save("ghp_made-up-by-lena");

    account.login_changed();

    let me = account.fetch(&whole()).await.expect("data").data;
    assert_eq!(
        me.and_then(|data| data.me).map(|me| me.name).as_deref(),
        Some("lena")
    );
}

/// After a sync by hand, as the settings are read then.
#[tokio::test]
async fn other_repos_need_no_new_login() {
    let world = World::new();
    let account = world.account();
    repos(&account).await.expect("data");

    world.write("", &["shop/pay", "shop/web"]);
    account.try_login_again();
    assert_eq!(repos(&account).await.map(|repos| repos.len()), Ok(2));
    assert_eq!(world.logins(), 1);

    world.write("user = \"alex\"", &["shop/pay", "shop/web"]);
    account.try_login_again();
    repos(&account).await.expect("data");
    assert_eq!(world.logins(), 2, "it could be somebody else now");
}

#[tokio::test]
async fn the_settings_say_where_the_login_comes_from() {
    let world = World::new();
    world.write("login = \"gh\"", &["shop/pay"]);
    let error = problem(&world.account()).await;
    assert!(
        error.contains("gh isn't installed"),
        "the own token doesn't count: {error}"
    );

    world.write("login = \"own\"", &["shop/pay"]);
    let empty = world.account_with(Arc::new(MemoryStore::default()));
    let error = problem(&empty).await;
    let next = "Run: cruisectl login github --profile work";
    assert!(error.contains(next), "{error}");
    let logins = world.logins.lock().expect("lock").clone();
    assert_eq!(
        logins,
        [(TokenFrom::Gh, None)],
        "without a token, nothing is sent"
    );
}

#[tokio::test]
async fn a_broken_keyring_is_named_if_gh_has_no_login_either() {
    let world = World::new();
    let account = world.account_with(Arc::new(MemoryStore::broken()));

    let error = problem(&account).await;

    assert!(error.contains("gh isn't installed"), "{error}");
    assert!(error.contains("CRUISECTL_GITHUB_TOKEN"), "{error}");
}

#[tokio::test]
async fn mistakes_in_the_settings_are_explained() {
    let world = World::new();
    world.write("host = \"example.com\"", &["shop/pay"]);

    let error = problem(&world.account()).await;

    assert!(error.contains("line 2: Write github.com"), "{error}");
    assert_eq!(world.logins(), 0);
}

/// The settings can name another host than the one it was made for.
#[tokio::test]
async fn an_own_token_goes_to_no_other_host() {
    let world = World::new();
    for (login, what) in [("own", "No connection"), ("gh", "gh"), ("any", "gh isn't")] {
        let login = if login == "any" {
            String::new()
        } else {
            format!("\nlogin = \"{login}\"")
        };
        world.write(&format!("host = \"example.ghe.com\"{login}"), &["shop/pay"]);

        let error = problem(&world.account()).await;

        assert!(error.contains(what), "{error}");
        let is_named = error.contains("The token in your keyring is for another host.");
        assert_eq!(is_named, !login.contains("gh"), "{error}");
        let next = "cruisectl login github --profile work";
        assert!(error.ends_with(next), "{error}");
    }
    assert_eq!(world.fake.seen().len(), 0);
}

/// "Try again in a moment" would never help.
#[tokio::test]
async fn a_deed_after_a_failed_login_says_what_is_wrong() {
    let world = World::new();
    world.save("ghp_expired");
    let account = world.account();
    let why = problem(&account).await;

    let made = account.make(ALEX, &deeds()[0]).await;
    assert_eq!(made, Err(PortError::NotSent(why)));

    world.write("host = \"example.com\"", &["shop/pay"]);
    let account = world.account();
    let why = problem(&account).await;
    let made = account.make(ALEX, &deeds()[0]).await;
    assert_eq!(made, Err(PortError::NotSent(why)));
}

/// It could take a minute, and nobody can have seen anything to act on yet.
#[tokio::test]
async fn a_deed_does_not_wait_for_a_login() {
    let world = World::new();

    let made = world.account().make(ALEX, &deeds()[0]).await;

    let soon = "GitHub isn't connected yet. Try again in a moment.";
    assert_eq!(made, Err(PortError::NotSent(soon.into())));
    assert_eq!(world.logins(), 0);
}

#[tokio::test]
async fn the_log_knows_every_token_of_gh() {
    let mut world = World::new();
    let script = world.with_gh("gho_made-up-old");
    let let_in = |token: &'static str| {
        world.fake.edit(|data| data.let_in(token, 101, "alex"));
    };
    let_in("gho_made-up-old");
    let account = world.account();
    repos(&account).await.expect("data");
    assert_eq!(world.hidden.redact("gho_made-up-old"), "***");

    // GitHub refuses the old one, and gh has renewed it.
    world.fake.edit(|data| data.expire("gho_made-up-old"));
    let_in("gho_made-up-new");
    fs::write(script, "echo gho_made-up-new").expect("write");
    repos(&account).await.expect("data");

    assert_eq!(world.hidden.redact("gho_made-up-new"), "***");
}

#[tokio::test]
async fn a_token_is_hidden_even_if_github_refuses_it() {
    let world = World::new();
    world.save("ghp_expired");

    problem(&world.account()).await;

    assert_eq!(world.hidden.redact("ghp_expired"), "***");
}

#[tokio::test]
async fn what_is_new_is_asked_for_if_the_login_may() {
    let world = World::new();
    let ask = GitHubAsk {
        watched: true,
        ..whole()
    };

    world.account().fetch(&ask).await.expect("data");

    assert_eq!(world.asked("/notifications"), 1);
    assert!(world.asks_for_teams(), "it may see their names");
}

/// GitHub changes the scopes of a token without a new one, so nobody logs in again.
#[tokio::test]
async fn a_sync_by_hand_notices_other_scopes() {
    let none = "repo";
    let teams = "read:org, repo";
    for (old, new) in [(none, teams), (teams, none)] {
        let world = World::new();
        let may = |scopes| {
            world
                .fake
                .edit(|data| *data = std::mem::take(data).scopes(scopes));
        };
        may(old);
        let account = world.account();
        assert_eq!(problems(&account, &whole()).await, [""; 0]);
        may(new);
        let is_refused = !problems(&account, &whole()).await.is_empty();
        assert_eq!(is_refused, new == none, "GitHub refuses the whole question");

        account.try_login_again();

        assert_eq!(problems(&account, &whole()).await, [""; 0]);
        assert_eq!(world.asks_for_teams(), new == teams);
        assert_eq!(world.logins(), 2);
    }
}

const NOBODY: &str = "echo 'no oauth token found for github.com' >&2; exit 1";

/// A login that GitHub could do more for, so a sync by hand looks for a new one.
async fn limited(world: &World) -> GitHubAccount {
    world
        .fake
        .edit(|data| *data = std::mem::take(data).scopes("repo"));
    let account = world.account();
    repos(&account).await.expect("data");
    account
}

/// The user would lose GitHub, although nothing is wrong with the login.
#[tokio::test]
async fn a_login_stays_if_nobody_can_say_whether_it_changed() {
    let oops = || Reply::says(500, "Oops");
    for what in [
        "gh fails",
        "locked keyring",
        "gh, no answer",
        "own, no answer",
    ] {
        let mut world = World::new();
        let script = what.starts_with("gh").then(|| world.with_gh(TOKEN));
        let account = limited(&world).await;
        match (what, &script) {
            ("gh fails", Some(script)) => fs::write(script, "exit 1").expect("write"),
            ("locked keyring", _) => world.store.break_down(),
            _ => world.fake.on("GET", API, "/user", oops()),
        }

        account.try_login_again();

        let made = account.make(ALEX, &deeds()[0]).await;
        let made = format!("{made:?}");
        assert!(!made.contains("isn't connected yet"), "{what}: {made}");
        assert!(repos(&account).await.is_ok(), "{what}");
        assert_eq!(world.logins(), 2, "{what}");

        // It is still looked for with the next sync.
        if what == "gh fails" {
            world.with_gh(TOKEN);
            world
                .fake
                .edit(|data| *data = std::mem::take(data).scopes("read:org, repo"));
            account.try_login_again();
            repos(&account).await.expect("data");
            assert!(world.asks_for_teams(), "{what}");
        }
    }
}

/// Otherwise the user would act as somebody whom they have left.
#[tokio::test]
async fn a_login_that_was_changed_or_removed_does_not_stay() {
    let lena = "ghp_made-up-by-lena";
    let oops = || Reply::says(500, "Oops");
    for what in [
        "gh logged out",
        "gh logged out, locked keyring",
        "gh not installed",
        "gh is somebody else",
        "gh, refused, then no answer",
        "own, deleted",
        "own, deleted, gh fails",
        "own, replaced",
        "refused",
        "logged out",
        "logged out during a sync",
        "other settings",
    ] {
        let mut world = World::new();
        let script = world.with_gh(TOKEN);
        if what.starts_with("own") {
            fs::write(&script, NOBODY).expect("write");
        } else {
            world.store.delete(Service::Github).expect("delete");
        }
        let account = limited(&world).await;
        world.fake.edit(|data| data.let_in(lena, 102, "lena"));
        match what {
            "gh logged out" => fs::write(script, NOBODY).expect("write"),
            "gh logged out, locked keyring" => {
                fs::write(script, NOBODY).expect("write");
                world.store.break_down();
            }
            "gh not installed" => fs::remove_file(world.program()).expect("remove"),
            "gh, refused, then no answer" => {
                let asked = world.folder.path().join("asked");
                let asked = asked.display();
                let text = format!(
                    "if [ -e '{asked}' ]; then echo {lena}; else touch '{asked}'; echo {TOKEN}; fi"
                );
                fs::write(script, text).expect("write");
                world.fake.edit(|data| data.expire(TOKEN));
                world.fake.on("GET", API, "/user", oops());
            }
            "gh is somebody else" => {
                fs::write(script, format!("echo {lena}")).expect("write");
                world.fake.on("GET", API, "/user", oops());
            }
            "own, deleted" => {
                world.store.delete(Service::Github).expect("delete");
            }
            "own, deleted, gh fails" => {
                world.store.delete(Service::Github).expect("delete");
                fs::write(script, "exit 1").expect("write");
            }
            "own, replaced" => {
                world.save(lena);
                world.fake.on("GET", API, "/user", oops());
            }
            "refused" => world.fake.edit(|data| data.expire(TOKEN)),
            "logged out" | "logged out during a sync" => {
                fs::write(script, "exit 1").expect("write");
            }
            _ => {
                world.write("user = \"lena\"", &["shop/pay"]);
                fs::write(script, "exit 1").expect("write");
            }
        }
        let before = world.asked("/graphql");

        if what != "logged out" {
            account.try_login_again();
        }
        if what.starts_with("logged out") {
            account.login_changed();
        }

        let why = repos(&account).await.expect_err(what).to_string();
        let made = account.make(ALEX, &deeds()[0]).await;
        assert_eq!(made, Err(PortError::NotSent(why)), "{what}");
        assert_eq!(world.asked("/graphql"), before, "{what}");
    }
}

/// The list isn't read as often as the one on the screen.
#[tokio::test]
async fn a_single_question_that_is_refused_counts_too() {
    let world = World::new();
    let account = world.account();
    repos(&account).await.expect("data");
    world
        .fake
        .edit(|data| *data = std::mem::take(data).scopes("repo"));
    let one = GitHubAsk {
        changed: vec![PrId {
            repo: "shop/pay".into(),
            number: 7,
        }],
        ..GitHubAsk::default()
    };
    assert_eq!(problems(&account, &one).await.len(), 1);

    account.try_login_again();
    repos(&account).await.expect("data");

    assert_eq!(world.logins(), 2);
}

/// The one who sent the deed is logged out, and the one of now is no worse for it.
#[tokio::test]
async fn a_look_for_the_deed_of_somebody_else_costs_no_login() {
    let world = World::new();
    let account = world.account();
    repos(&account).await.expect("data");

    let found = account.find_out("102", &deeds()[0], &Sent::default()).await;
    assert!(matches!(found, Err(PortError::Login { .. })), "{found:?}");
    account.try_login_again();
    repos(&account).await.expect("data");

    assert_eq!(world.logins(), 1);
}

#[tokio::test]
async fn the_ai_reviewers_of_the_settings_count_from_the_start() {
    let world = World::new();
    world.write("ai_reviewers = [\"helper\"]", &["shop/pay"]);
    let mut pr = node(7);
    let helper = json!({"__typename": "User", "databaseId": 104, "login": "helper"});
    pr["reviewRequests"] = json!({"totalCount": 1, "nodes": [{"requestedReviewer": helper}]});
    let data = json!({"repository": {
        "viewerPermission": "WRITE",
        "defaultBranchRef": {"name": "main"},
        "pullRequests": {"pageInfo": {"hasNextPage": false, "endCursor": null}, "nodes": [pr]},
    }});
    let data = Data::default()
        .person(TOKEN, 101, "alex")
        .query("OpenPrs", Reply::graph(&data, &[]));
    world.fake.hold(data);

    let fetched = world.account().fetch(&whole()).await.expect("data");

    let prs = fetched.data.expect("data").prs;
    let clean = format!("{:?}", prs[0].clean);
    assert!(clean.contains("AiReviewPending(\"helper\")"), "{clean}");
}

#[tokio::test]
async fn no_second_login_starts_while_one_is_on_its_way() {
    let world = World::new();
    let person = json!({"id": 101, "login": "alex"});
    let slow = Reply::json(200, &person).after(std::time::Duration::from_millis(400));
    world.fake.on("GET", API, "/user", slow);
    let account = world.account();
    let later = async {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        world.write("", &["shop/pay", "shop/web"]);
        repos(&account).await
    };

    let (first, second) = tokio::join!(repos(&account), later);

    assert!(first.is_ok() && second.is_ok());
    assert_eq!(world.logins(), 1);
}

#[tokio::test]
async fn a_keyring_without_a_token_is_asked_again_after_a_sync() {
    let world = World::new();
    world.write("login = \"own\"", &["shop/pay"]);
    world.store.delete(Service::Github).expect("delete");
    let account = world.account();
    let error = problem(&account).await;
    world.save(TOKEN);
    assert_eq!(
        problem(&account).await,
        error,
        "it isn't asked all the time"
    );

    account.try_login_again();

    assert!(repos(&account).await.is_ok());
}

#[tokio::test]
async fn a_sync_by_hand_reads_the_lists_again() {
    let world = World::new();
    let account = world.account();
    repos(&account).await.expect("data");
    let next = GitHubAsk::default();
    account.fetch(&next).await.expect("nothing new");
    assert_eq!(world.asked("/graphql"), 1);

    account.try_login_again();
    account.fetch(&next).await.expect("data");

    assert_eq!(world.asked("/graphql"), 2);
}

#[tokio::test]
async fn the_time_of_github_is_known_once_somebody_is_logged_in() {
    let world = World::new();
    let date = "Thu, 24 Dec 2026 10:00:00 GMT";
    let limits = Reply::json(200, &json!({})).header("Date", date);
    world.fake.on("GET", API, "/rate_limit", limits);
    let account = world.account();
    assert_eq!(account.now().await, None);

    repos(&account).await.expect("data");

    assert!(account.now().await.is_some());
}

/// Else the whole engine would stand still, and nobody could even stop it.
#[tokio::test]
async fn settings_that_hang_hold_nobody_up() {
    let world = World::new();
    let account = world.account();
    hang(&world.settings());
    let start = Instant::now();

    // What was read before still counts.
    assert_eq!(repos(&account).await, Ok(vec!["shop/pay".to_string()]));
    for _ in 0..10 {
        assert_eq!(account.quick_environments("shop/pay"), [""; 0]);
    }
    assert!(start.elapsed() < HANGS / 2);

    let account = world.account();
    for _ in 0..10 {
        let why = problem(&account).await;
        assert_eq!(why, "The disk took too long.");
    }
    assert!(start.elapsed() < HANGS);
}

/// Such as with many repos on a slow network disk.
#[tokio::test]
async fn settings_on_a_slow_disk_still_lead_to_a_login() {
    let mut world = World::new();
    world.soon = SOON;
    let good = fs::read_to_string(world.settings()).expect("settings");
    fs::write(world.settings(), "[oops").expect("write");
    let account = world.account();
    slow_down(&world.settings(), Duration::from_secs(1), &good);

    let start = Instant::now();
    assert!(repos(&account).await.is_err());
    account.try_login_again();
    assert!(
        start.elapsed() < Duration::from_millis(800),
        "nobody waits for it"
    );

    tokio::time::sleep(Duration::from_secs(2)).await;
    assert!(repos(&account).await.is_ok());
}

/// An approval can't be undone, so what the settings said a moment ago doesn't count.
#[tokio::test]
async fn a_late_answer_never_makes_an_environment_quick() {
    let world = World::new();
    let account = world.account();
    repos(&account).await.expect("a connection");
    let without = fs::read_to_string(world.settings()).expect("settings");
    world.add("quick_environments = [\"staging\"]");
    let with = fs::read_to_string(world.settings()).expect("settings");
    let longer_than_anybody_waits = Duration::from_millis(2_500);

    slow_down(&world.settings(), longer_than_anybody_waits, &with);
    assert_eq!(account.quick_environments("shop/pay"), [""; 0], "too late");
    tokio::time::sleep(Duration::from_millis(1_500)).await;

    slow_down(&world.settings(), longer_than_anybody_waits, &without);
    let quick = account.quick_environments("shop/pay");
    assert_eq!(quick, [""; 0], "taken out meanwhile");
}
