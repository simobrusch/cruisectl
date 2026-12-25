//! Whose login it is, and what happens once it's no longer good.

use std::fs;
use std::time::Duration;

use reqwest::Method;

use super::gh::Script;
use super::*;
use crate::domain::Person;
use crate::github::login::{Abilities, Connected, Source, TokenKind, first_that_works};

pub(super) const OLD: &str = "gho_made-up-old";
pub(super) const NEW: &str = "gho_made-up-new";

pub(super) fn by_gh(user: Option<&str>) -> Token {
    Token::Gh {
        host: "github.com".into(),
        user: user.map(String::from),
    }
}

pub(super) async fn connect(fake: &Fake, gh: &Gh, token: Token) -> Result<Connected, Failed> {
    connect_over(web(fake), gh, "github.com", token).await
}

/// A client with the login of `gh`, which has expired since.
pub(super) async fn expired(script: &Script, new: Data) -> (Fake, Client) {
    let fake = Fake::start();
    fake.hold(
        new.person(OLD, 101, "alex")
            .page(PAY, json!({"name": "pay"})),
    );
    let connected = connect(&fake, &script.gh(), by_gh(None)).await;
    let connected = connected.expect("a client");
    assert_eq!(
        (connected.me.id.as_str(), connected.source),
        (ALEX, Source::Gh)
    );
    fake.edit(|github| github.expire(OLD));
    (fake, connected.client)
}

async fn write(client: &Client) -> Option<Failed> {
    let body = json!({});
    client.send(ALEX, Method::POST, &REPO, &body).await.err()
}

#[tokio::test(start_paused = true)]
async fn the_kind_of_a_token_says_what_it_can_do() {
    for (token, kind, checks, notifications) in [
        ("gho_made-up", TokenKind::Gh, true, true),
        ("ghp_made-up", TokenKind::Classic, true, true),
        ("github_pat_made-up", TokenKind::FineGrained, false, false),
        ("ghu_made-up", TokenKind::App, true, false),
        ("made-up", TokenKind::Other, true, true),
    ] {
        let fake = Fake::start();
        fake.hold(Data::default().person(token, 101, "alex"));

        let own = Token::Own(Secret::new(token));
        let connected = connect(&fake, &no_gh(), own).await.expect("a client");
        let Connected {
            client,
            me,
            abilities,
            source,
        } = connected;

        let person = Person {
            id: ALEX.into(),
            name: "alex".into(),
        };
        assert_eq!((&me, client.me()), (&person, &person));
        assert_eq!(source, Source::Own);
        let expected = Abilities {
            checks,
            teams: true,
            notifications,
            kind,
        };
        assert_eq!(abilities, expected);
        assert_eq!(abilities.warning().is_some(), !checks);
    }
}

#[tokio::test(start_paused = true)]
async fn a_classic_token_without_scopes_gets_no_notifications() {
    let fake = Fake::start();
    fake.hold(alex());
    let person = json!({"id": 101, "login": "alex"});
    let user = Reply::json(200, &person).header("X-OAuth-Scopes", "gist");
    fake.on("GET", API, "/user", user);

    let own = Token::Own(Secret::new(MINE));
    let connected = connect(&fake, &no_gh(), own).await.expect("a client");

    assert!(!connected.abilities.notifications);
}

#[tokio::test(start_paused = true)]
async fn only_github_in_the_cloud_gets_a_login() {
    for (host, api) in [
        ("github.com", Some("api.github.com")),
        ("GitHub.com", Some("api.github.com")),
        ("shop.ghe.com", Some("api.shop.ghe.com")),
        ("ghe.com", None),
        ("a.b.ghe.com", None),
        ("github.com.example.net", None),
        ("shop.ghe.com@example.net", None),
        ("example.net/.ghe.com", None),
        ("example.net#.ghe.com", None),
        ("", None),
    ] {
        let fake = Fake::start();
        let own = Token::Own(Secret::new(MINE));

        let answer = connect_over(web(&fake), &no_gh(), host, own).await;

        assert!(answer.is_err());
        let hosts = fake
            .seen()
            .into_iter()
            .map(|x| x.url.host_str().map(String::from));
        let hosts: Vec<_> = hosts.flatten().collect();
        assert_eq!(hosts, api.into_iter().collect::<Vec<_>>(), "{host}");
    }
}

/// The token of one host must not go to another one.
#[tokio::test]
async fn the_login_of_another_host_is_not_even_asked_for() {
    let script = Script::with_lines(&[OLD]);
    let fake = Fake::start();
    fake.hold(Data::default().person(OLD, 101, "alex"));
    let token = Token::Gh {
        host: "shop.ghe.com".into(),
        user: None,
    };

    let answer = connect(&fake, &script.gh(), token).await;

    assert!(matches!(answer, Err(Failed::Refused(_))), "{answer:?}");
    assert!(script.calls().is_empty() && fake.seen().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_new_token_is_made_where_the_old_one_was_refused() {
    let fake = Fake::start();
    fake.hold(Data::default());
    for host in ["github.com", "shop.ghe.com"] {
        let own = Token::Own(Secret::new(MINE));
        let answer = connect_over(web(&fake), &no_gh(), host, own).await;
        let error = answer.expect_err("should be refused").to_string();
        assert!(
            error.contains(&format!("https://{host}/settings/tokens")),
            "{error}"
        );
    }
}

/// Our own token could be somebody else's, so it doesn't hide a problem of `gh`.
#[tokio::test]
async fn a_problem_of_gh_is_shown_and_not_gone_around() {
    let fake = Fake::start();
    fake.hold(alex());
    let hint = "gh auth";
    for (text, word) in [
        (
            "echo 'the token for github.com has expired' >&2; exit 1",
            "expired",
        ),
        ("echo 'unknown flag: --user made-up' >&2; exit 1", hint),
        ("echo 'failed to read the keyring' >&2; exit 1", hint),
        ("kill -9 $$", hint),
    ] {
        let script = Script::new(text);
        let own = Some(Secret::new(MINE));

        let answer = first_that_works(web(&fake), &script.gh(), "github.com", None, own).await;

        let error = answer.expect_err("should fail");
        assert!(matches!(error, Failed::Login(_)), "{error:?}");
        let error = error.to_string();
        assert!(
            error.contains(word) && !error.contains("made-up"),
            "{error}"
        );
    }
    assert!(fake.seen().is_empty());
    // A locked keyring looks the same for `gh` as no login.
    let script = Script::new("echo 'no oauth token found for github.com' >&2; exit 1");
    let answer = first_that_works(web(&fake), &script.gh(), "github.com", None, None).await;
    let error = answer.expect_err("nobody").to_string();
    assert!(
        error.contains("keyring") && error.contains("gh auth login"),
        "{error}"
    );
}

#[tokio::test(start_paused = true)]
async fn an_own_token_that_is_refused_is_tried_once() {
    let (fake, client) = start(alex().page(PAY, json!({"name": "pay"}))).await;
    fake.edit(|github| github.expire(MINE));

    for _ in 0..3 {
        let error = read(&client).await.expect_err("should fail");
        assert!(matches!(error, Failed::Login(_)), "{error:?}");
    }
    assert!(matches!(write(&client).await, Some(Failed::Login(_))));

    assert_eq!(asked(&fake).len(), 1);
    // Only the user can ask for another try.
    fake.edit(|github| github.let_in(MINE, 101, "alex"));
    client.try_login_again();
    assert!(read(&client).await.is_ok());
}

#[tokio::test]
async fn an_expired_gh_token_is_asked_for_once() {
    let script = Script::with_lines(&[OLD, NEW]);
    let (fake, client) = expired(&script, Data::default().person(NEW, 101, "alex")).await;
    let mine = client.for_user();

    let answers = tokio::join!(read(&client), read(&mine), read(&client));

    assert!(answers.0.is_ok() && answers.1.is_ok() && answers.2.is_ok());
    assert_eq!(script.calls().len(), 2, "at the start and after the 401");
    let used = asked(&fake);
    let old = used
        .iter()
        .filter(|seen| seen.bearer() == Some(OLD))
        .count();
    assert!((1..=2).contains(&old), "{old}");
}

#[tokio::test]
async fn a_change_goes_on_with_the_new_token() {
    let script = Script::with_lines(&[OLD, NEW]);
    let (fake, client) = expired(&script, Data::default().person(NEW, 101, "alex")).await;

    let answer = write(&client).await;

    // This GitHub has no answer to it, but it arrived.
    assert_eq!(answer, Some(Failed::NotFound));
    let seen = asked(&fake);
    let used: Vec<_> = seen.iter().filter_map(Seen::bearer).collect();
    assert_eq!(used, [OLD, NEW], "the first one was refused");
}

#[tokio::test]
async fn the_same_token_again_ends_it() {
    let script = Script::with_lines(&[OLD]);
    let (fake, client) = expired(&script, Data::default()).await;

    for _ in 0..3 {
        let error = read(&client).await.expect_err("should fail");
        assert!(matches!(error, Failed::Login(_)), "{error:?}");
        assert!(error.to_string().contains("gh auth login"), "{error}");
    }

    assert_eq!(script.calls().len(), 2);
    assert_eq!(asked(&fake).len(), 1);
}

#[tokio::test]
async fn nothing_is_sent_with_the_token_of_another_person() {
    let script = Script::with_lines(&[OLD, NEW]);
    let (fake, client) = expired(&script, Data::default().person(NEW, 102, "lena")).await;

    let error = write(&client).await.expect("should fail");

    assert!(matches!(error, Failed::NotSent(_)), "{error:?}");
    assert!(error.to_string().contains("lena"), "{error}");
    let used = asked(&fake);
    assert!(used.iter().all(|seen| seen.bearer() == Some(OLD)));
    // Nothing is read in her name either.
    assert!(matches!(read(&client).await, Err(Failed::Login(_))));
    assert_eq!(asked(&fake).len(), 1);
}

#[tokio::test]
async fn the_first_token_of_gh_can_be_expired_too() {
    let script = Script::with_lines(&[OLD, NEW]);
    let fake = Fake::start();
    fake.hold(Data::default().person(NEW, 101, "alex"));
    assert!(connect(&fake, &script.gh(), by_gh(None)).await.is_ok());

    let script = Script::with_lines(&[OLD]);
    let error = connect(&fake, &script.gh(), by_gh(None)).await.err();
    assert!(matches!(error, Some(Failed::Login(_))), "{error:?}");
    let old = fake
        .seen()
        .iter()
        .filter(|x| x.bearer() == Some(OLD))
        .count();
    assert_eq!(old, 2, "once for each script");
}

#[tokio::test]
async fn the_wrong_person_in_gh_is_named() {
    let fake = Fake::start();
    fake.hold(Data::default().person(OLD, 101, "alex"));
    let script = Script::with_lines(&[OLD]);

    assert!(
        connect(&fake, &script.gh(), by_gh(Some("Alex")))
            .await
            .is_ok()
    );
    let error = connect(&fake, &script.gh(), by_gh(Some("lena")))
        .await
        .err();

    let text = error.expect("should fail").to_string();
    assert!(text.contains("alex") && text.contains("lena"), "{text}");
}

#[tokio::test]
async fn gh_comes_first_and_the_own_token_second() {
    let fake = Fake::start();
    fake.hold(alex().person(OLD, 102, "lena"));
    let with = async |gh: Gh, own: Option<&str>| {
        let own = own.map(Secret::new);
        let connected = first_that_works(web(&fake), &gh, "github.com", None, own).await;
        connected.map(|x| (x.me.name, x.source))
    };
    let nobody = Script::new("echo 'no oauth token found for github.com' >&2; exit 1");
    let alex = Ok(("alex".into(), Source::Own));

    let both = with(Script::with_lines(&[OLD]).gh(), Some(MINE)).await;
    assert_eq!(both, Ok(("lena".into(), Source::Gh)));
    assert_eq!(with(no_gh(), Some(MINE)).await, alex);
    assert_eq!(with(nobody.gh(), Some(MINE)).await, alex);
    let error = with(no_gh(), None).await.expect_err("nobody");
    assert!(matches!(error, Failed::Login(_)), "{error:?}");
    // A login that GitHub refuses is a problem to show, not to go around.
    let error = with(Script::with_lines(&[NEW]).gh(), Some(MINE)).await;
    assert!(matches!(error, Err(Failed::Login(_))), "{error:?}");
}

#[tokio::test]
async fn a_gh_that_waits_for_the_keyring_ends_no_login() {
    // The second answer comes once the keyring is open.
    let script = Script::new(&format!(
        "echo x >> calls
         [ $(wc -l < calls) = 1 ] && echo {OLD} && exit
         while [ ! -e go ]; do sleep 0.02; done
         echo {NEW}"
    ));
    let gh = script.gh().waiting(Duration::from_secs(2));
    let fake = Fake::start();
    let both = Data::default().person(OLD, 101, "alex");
    let both = both.person(NEW, 101, "alex");
    fake.hold(both.page(PAY, json!({"name": "pay"})));
    let client = connect(&fake, &gh, by_gh(None))
        .await
        .expect("a client")
        .client;
    fake.edit(|github| github.expire(OLD));

    let error = read(&client).await.expect_err("should fail");
    assert!(matches!(error, Failed::NoAnswer(_)), "{error:?}");
    assert!(error.to_string().contains("keyring"), "{error}");
    let error = write(&client).await;
    assert!(matches!(error, Some(Failed::NotSent(_))), "{error:?}");

    fs::write(script.path("go"), "").expect("should write");
    // A slow computer can need longer than this `gh` is waited for.
    let mut tries = 0..20;
    while read(&client).await.is_err() {
        assert!(tries.next().is_some(), "it never goes on");
    }
    let old = asked(&fake)
        .iter()
        .filter(|x| x.bearer() == Some(OLD))
        .count();
    assert_eq!(old, 1, "a refused token isn't tried again");
}

/// GitHub names only the largest scopes that a token has.
#[tokio::test(start_paused = true)]
async fn a_login_that_may_not_read_teams_is_named() {
    for (scopes, may) in [
        ("repo", false),
        ("admin:org_hook, repo, user", false),
        ("gist, read:org, repo", true),
        ("repo, write:org", true),
        ("admin:org, repo", true),
        ("read:discussion, repo", true),
        ("repo, write:discussion", true),
    ] {
        let fake = Fake::start();
        fake.hold(alex().scopes(scopes));

        let own = Token::Own(Secret::new(MINE));
        let connected = connect(&fake, &no_gh(), own).await.expect("a client");

        let warning = connected.abilities.warning();
        assert_eq!(warning.is_none(), may, "{scopes}: {warning:?}");
        // An engine that runs learns of it only then.
        let next = "add the scope read:org to your token. \
                    If cruisectl is running, sync once with :sync after that.";
        assert!(warning.is_none_or(|text| text.ends_with(next)));
    }
}

#[tokio::test(start_paused = true)]
async fn the_advice_names_every_scope_that_is_needed() {
    let fake = Fake::start();
    fake.hold(Data::default().person("github_pat_made-up", 101, "alex"));

    let own = Token::Own(Secret::new("github_pat_made-up"));
    let connected = connect(&fake, &no_gh(), own).await.expect("a client");

    let warning = connected.abilities.warning().expect("a warning");
    assert!(warning.contains("scopes repo and read:org"), "{warning}");
}
