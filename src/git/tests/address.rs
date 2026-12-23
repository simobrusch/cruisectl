use crate::git::address::without_logins;
use crate::git::{Address, GitError, RepoName};

#[test]
fn usual_addresses_are_taken_as_they_are() {
    let addresses = [
        "https://github.com/shop/pay.git",
        "git@github.com:shop/pay.git",
        "github:pay",
        "ssh://git@github.com:22/shop/pay",
        "/srv/git/pay.git",
        "file:///srv/git/pay.git",
        "ssh://git@[::1]/shop/pay",
    ];
    for address in addresses {
        assert_eq!(Address::parse(address).expect(address).as_str(), address);
    }
}

#[test]
fn addresses_that_run_something_or_mean_an_option_are_refused() {
    let addresses = [
        "",
        "ext::sh -c touch% marker",
        "fd::17",
        "ext::https://github.com/shop/pay",
        "evil://github.com/shop/pay",
        "git://github.com/shop/pay",
        "--upload-pack=touch marker",
        "-oProxyCommand=x:pay",
        "ssh://-oProxyCommand=x/pay",
        "https://github.com/shop\n/pay",
        "../pay",
        "pay",
        "./a:b",
    ];
    for address in addresses {
        let error = Address::parse(address).expect_err(address);
        assert!(matches!(error, GitError::Address(_)), "{address}: {error}");
    }
}

#[test]
fn a_login_in_an_address_is_not_shown() {
    let address = Address::parse("https://alex@example.com/shop/pay").expect("address");

    assert_eq!(address.to_string(), "https://example.com/shop/pay");
    assert_eq!(
        format!("{address:?}"),
        "Address(https://example.com/shop/pay)"
    );
    let text = "fatal: 'https://alex:s3cret@example.com/x@y' and ssh://git@host/z failed";
    let clean = "fatal: 'https://example.com/x@y' and ssh://host/z failed";
    assert_eq!(without_logins(text), clean);
}

#[test]
fn a_repo_name_is_two_plain_words() {
    assert_eq!(
        RepoName::parse("shop/.github").expect("fine").as_str(),
        "shop/.github"
    );
    for name in [
        "shop",
        "shop/pay/x",
        "../pay",
        "shop/..",
        "/pay",
        "shop/p y",
        "",
    ] {
        assert_eq!(
            RepoName::parse(name),
            Err(GitError::RepoName(name.to_string()))
        );
    }
}

#[test]
fn an_address_with_a_password_is_refused_and_not_repeated() {
    let addresses = [
        "https://alex:s3cret@example.com/shop/pay",
        "https://:s3cret@example.com/shop/pay",
        "https://ghp_s3cret@github.com/shop/pay",
        "ssh://git:s3cret@example.com/shop/pay",
    ];
    for address in addresses {
        let error = Address::parse(address).expect_err("has a password");
        assert_eq!(error, GitError::Password);
        let text = error.to_string();
        assert!(!text.contains("s3cret") && text.contains("git remote set-url"));
    }
    for address in ["https://alex@example.com/x", "https://example.com/a:b@c"] {
        assert!(Address::parse(address).is_ok(), "{address}");
    }
}
