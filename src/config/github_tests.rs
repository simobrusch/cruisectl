use super::tests::{one, parse, problems, repo};
use super::*;

fn github(rest: &str) -> GitHubConfig {
    let config = parse(&format!("[github]\n{rest}\n")).expect("should load");
    config.github
}

#[test]
fn github_works_without_any_settings() {
    let none = parse("").expect("should load").github;

    assert_eq!(none.host, "github.com");
    assert_eq!((none.user, none.token), (None, TokenFrom::Any));
    assert_eq!(none.ai_reviewers, [""; 0]);
}

#[test]
fn every_setting_of_github_is_read() {
    let all = github(
        "host = \"Example.ghe.com\"\nuser = \"alex\"\nlogin = \"gh\"\n\
         ai_reviewers = [\"review-robot\"]",
    );

    assert_eq!(all.host, "example.ghe.com");
    assert_eq!(all.user.as_deref(), Some("alex"));
    assert_eq!(all.token, TokenFrom::Gh);
    assert_eq!(all.ai_reviewers, ["review-robot"]);
    assert_eq!(github("login = \"own\"").token, TokenFrom::Own);
}

/// The token is sent to this host, so nothing else may count as one.
#[test]
fn only_a_host_of_github_is_accepted() {
    let hosts = [
        "https://github.com",
        "github.com.example.com",
        "example.com",
        ".ghe.com",
        "a.b.ghe.com",
        "api.github.com",
        "",
    ];
    for host in hosts {
        let found = problems(&format!("[github]\nhost = \"{host}\""));
        let message = "Write github.com, or an address like example.ghe.com.";
        assert_eq!(found, one(2, message), "{host}");
    }
}

#[test]
fn a_user_is_a_name_on_github() {
    for user in ["", "alex@example.com", "@alex", "two words"] {
        let found = problems(&format!("[github]\nuser = \"{user}\""));
        let message = "Write the name of your GitHub account, like alex, without an @.";
        assert_eq!(found, one(2, message), "{user}");
    }
}

#[test]
fn an_unknown_way_to_log_in_is_explained() {
    let found = problems("[github]\nlogin = \"ssh\"");

    let message = "Write \"gh\" for the login of gh, or \"own\" for the token of \
                   cruisectl login github. Remove the line to try both.";
    assert_eq!(found, one(2, message));
}

#[test]
fn a_token_in_the_settings_names_the_right_login() {
    for key in ["token", "Token", "api_token"] {
        let found = problems(&format!("[github]\n{key} = \"s3cret\""));

        let message = "Tokens don't belong in this file. Run: cruisectl login github";
        assert_eq!(found, one(2, message));
    }
}

#[test]
fn a_repo_may_name_itself_on_github() {
    let named = parse(&repo("github = \"shop/pay.api\"")).expect("should load");
    assert_eq!(named.repos[0].github.as_deref(), Some("shop/pay.api"));
    assert_eq!(parse(&repo("")).expect("should load").repos[0].github, None);

    let wrong = [
        "pay",
        "shop/pay/more",
        "/pay",
        "shop/",
        "shop/..",
        "https://github.com/shop/pay",
        "shop/pay?x",
        "sh op/pay",
    ];
    for name in wrong {
        let found = problems(&repo(&format!("github = \"{name}\"")));
        let message = "Write the owner and the name of the repo, like shop/pay.";
        assert_eq!(found, one(3, message), "{name}");
    }
}

#[test]
fn a_repo_may_name_its_quick_environments() {
    let quick = |line: &str| {
        let config = parse(&repo(line)).expect("should load");
        config.repos[0].quick_environments.clone()
    };

    assert_eq!(quick(""), [""; 0]);
    assert_eq!(quick("quick_environments = []"), [""; 0]);
    let named = quick("quick_environments = [\"staging\", \"Test 2\"]");
    assert_eq!(named, ["staging", "Test 2"]);
}

/// What isn't clear must not make an approval easier.
#[test]
fn a_quick_environment_is_a_name() {
    let message = "\"quick_environments\" must be a list of texts, like [\"a\", \"b\"].";
    for value in ["true", "\"staging\"", "[1]"] {
        let found = problems(&repo(&format!("quick_environments = {value}")));
        assert_eq!(found, one(3, message), "{value}");
    }
    let message = "Write the name of an environment, like staging.";
    for name in ["", "  "] {
        let found = problems(&repo(&format!("quick_environments = [\"{name}\"]")));
        assert_eq!(found, one(3, message), "{name:?}");
    }
}

#[test]
fn github_must_be_a_table() {
    let message = "\"github\" must be a table, like [github].";
    assert_eq!(problems("github = \"alex\""), one(1, message));
}
