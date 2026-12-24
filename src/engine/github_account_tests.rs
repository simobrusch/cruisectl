use std::fs;
use std::sync::Mutex as StdMutex;

use serde_json::json;
use tempfile::TempDir;

use super::*;
use crate::domain::samples::deeds;
use crate::github::connect_as;
use crate::github::fake::{Data, Fake, Reply};
use crate::github::tests::{no_gh, web};
use crate::secrets::SecretStore;
use crate::secrets::tests::MemoryStore;

const TOKEN: &str = "ghp_made-up-by-alex";
const ALEX: &str = "101";

/// From where a login should come, and as whom.
type Asked = (TokenFrom, Option<String>);

struct World {
    folder: TempDir,
    fake: Arc<Fake>,
    store: Arc<MemoryStore>,
    hidden: Hidden,
    logins: Arc<StdMutex<Vec<Asked>>>,
}

impl World {
    /// A profile with one repo, and with a token that works.
    fn new() -> Self {
        let fake = Fake::start();
        let empty = json!({"repository": {
            "viewerPermission": "WRITE",
            "defaultBranchRef": {"name": "main"},
            "pullRequests": {"pageInfo": {"hasNextPage": false, "endCursor": null}, "nodes": []},
        }});
        let data = Data::default().person(TOKEN, 101, "alex");
        fake.hold(data.query("OpenPrs", Reply::graph(&empty, &[])));
        let world = Self {
            folder: TempDir::new().expect("temp dir"),
            fake: Arc::new(fake),
            store: Arc::default(),
            hidden: Hidden::default(),
            logins: Arc::default(),
        };
        world.write("", &["shop/pay"]);
        world.save(TOKEN);
        world
    }

    fn settings(&self) -> PathBuf {
        self.folder.path().join("work.toml")
    }

    /// Settings with these repos, whose folders have no remote.
    fn write(&self, github: &str, repos: &[&str]) {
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

    fn save(&self, token: &str) {
        let saved = self.store.set(Service::Github, &Secret::new(token));
        saved.expect("should save");
    }

    fn account(&self) -> GitHubAccount {
        self.account_with(self.store.clone())
    }

    fn account_with(&self, store: Arc<dyn SecretStore>) -> GitHubAccount {
        let (fake, logins, hidden) = (self.fake.clone(), self.logins.clone(), self.hidden.clone());
        GitHubAccount::new(GitHubAccess {
            settings: self.settings(),
            flags: " --profile work".into(),
            store,
            env: Box::new(|_| None),
            connect: Box::new(move |wanted| {
                if let Some(own) = &wanted.own {
                    let shown = hidden.redact(own.expose());
                    assert_eq!(shown, "***", "it's hidden before anything is sent");
                }
                let login = (wanted.from, wanted.user.clone());
                logins.lock().expect("lock").push(login);
                let fake = fake.clone();
                Box::pin(async move { connect_as(web(&fake), &no_gh(), wanted).await })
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
