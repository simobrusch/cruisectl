use std::process::Command;

use super::world::World;
use crate::config::DEFAULT_BRANCH;
use crate::domain::StoryKey;
use crate::git::{GitError, NameError, Taken, branch_name, check_branch};

fn name(title: &str) -> String {
    named(DEFAULT_BRANCH, title).expect("should name")
}

fn named(pattern: &str, title: &str) -> Result<String, NameError> {
    branch_name(pattern, &StoryKey("PAY-142".to_string()), title, "Story")
}

#[test]
fn a_title_becomes_words_with_hyphens() {
    let cases = [
        ("Round totals", "feat/PAY-142-round-totals"),
        ("  Round -- totals!  ", "feat/PAY-142-round-totals"),
        ("Don't round 2.5 up", "feat/PAY-142-dont-round-2-5-up"),
        (
            "Größe ändern: Übersicht für",
            "feat/PAY-142-groesse-aendern-uebersicht-fuer",
        ),
        ("U\u{308}bersicht", "feat/PAY-142-uebersicht"),
        ("Café à la carte", "feat/PAY-142-cafe-a-la-carte"),
        ("合計", "feat/PAY-142"),
        ("", "feat/PAY-142"),
    ];

    for (title, expected) in cases {
        assert_eq!(name(title), expected);
    }
}

#[test]
fn a_title_adds_no_options_folders_or_steps_up() {
    let titles = [
        "--force",
        "../../etc/passwd",
        "a/b/c",
        "x.lock",
        "@{-1}",
        "main:main",
        "+refs/heads/main",
        "a\0b\nc",
        "{key}{title}",
        "$(touch marker)",
        "\u{202e}abc",
    ];

    for title in titles {
        let name = name(title);
        let rest = name.strip_prefix("feat/PAY-142").expect("start");
        let is_plain = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
        assert!(rest.chars().all(is_plain), "{name}");
        assert!(!rest.contains("--"), "{name}");
    }
}

#[test]
fn a_long_title_is_cut_at_a_word() {
    let title = "round the totals of every single invoice ".repeat(1000);
    let long = name(&title);
    assert!(long.len() <= 100, "{long}");
    assert!(long.len() > 80, "{long}");
    let words: Vec<&str> = title.split(' ').collect();
    let last = long.rsplit('-').next().expect("word");
    assert!(words.contains(&last), "{long}");

    assert_eq!(name(&"x".repeat(5000)).len(), 100);
}

#[test]
fn the_pattern_decides_the_form() {
    let cases = [
        ("{type}/{key:lower}-{title}", "feat/pay-142-round-totals"),
        ("alex/{title}/{key}", "alex/round-totals/PAY-142"),
        ("{key}", "PAY-142"),
    ];
    for (pattern, expected) in cases {
        assert_eq!(named(pattern, "Round totals").as_deref(), Ok(expected));
    }
    assert_eq!(
        named("alex/{title}/{key}", "").as_deref(),
        Ok("alex/PAY-142")
    );
}

#[test]
fn a_bad_pattern_is_named() {
    for pattern in ["{typ}/{key}", "{key", "{key:upper}"] {
        let error = named(pattern, "x").expect_err("bad");
        assert!(matches!(error, NameError::Pattern(_)), "{error}");
    }
    for pattern in [
        "-{key}",
        "a..{key}",
        "/{key}",
        "{key}/",
        "a b/{key}",
        "ä/{key}",
        "x/-{key}",
        "",
    ] {
        let error = named(pattern, "x").expect_err("bad");
        assert!(matches!(error, NameError::Invalid(_)), "{pattern}: {error}");
    }
    let error = named(&format!("{}/{{key}}", "x".repeat(100)), "y").expect_err("long");
    assert!(matches!(error, NameError::TooLong(_)), "{error}");
}

#[test]
fn the_type_comes_from_the_issue_type() {
    let cases = [
        ("Bug", "fix/PAY-142"),
        ("Task", "feat/PAY-142"),
        ("Chore", "chore/PAY-142"),
    ];
    for (issue_type, expected) in cases {
        let key = StoryKey("PAY-142".to_string());
        let name = branch_name("{type}/{key}", &key, "x", issue_type);
        assert_eq!(name.as_deref(), Ok(expected));
    }
}

#[test]
fn a_key_that_is_no_key_is_refused() {
    for key in ["", "../x", "-x", "PAY 1", "PAY/1", "{title}"] {
        let error = branch_name(DEFAULT_BRANCH, &StoryKey(key.to_string()), "x", "Bug");
        assert_eq!(error, Err(NameError::Key(key.to_string())));
    }
}

#[test]
fn the_check_is_as_strict_as_git() {
    let pieces = [
        "a", "/", ".", "-", "..", ".lock", "@", "{", " ", "~", "\\", "*", "é", "HEAD",
    ];
    let mut names: Vec<String> = pieces.iter().map(ToString::to_string).collect();
    for first in pieces {
        for second in pieces {
            names.extend(pieces.map(|third| format!("{first}{second}{third}")));
        }
    }
    let allowed: Vec<String> = names
        .into_iter()
        .filter(|x| check_branch(x).is_ok())
        .collect();
    assert!(allowed.len() > 50, "{allowed:?}");

    for name in allowed {
        let mut git = Command::new("git");
        let git = git.args(["check-ref-format", &format!("refs/heads/{name}")]);
        assert!(git.status().expect("git").success(), "{name}");
    }
}

#[tokio::test]
async fn a_long_branch_gets_a_short_folder() {
    let world = World::new().await;
    let start = format!("feat/{}/{}", "é".repeat(110), "a".repeat(200));
    let (one, two) = (format!("{start}b"), format!("{start}c"));

    let folder = world.create_for(&one).await;
    let other = world.create_for(&two).await;

    let name = folder.path().file_name().expect("name").len();
    assert!(name <= 200, "{name}");
    assert_ne!(folder.path(), other.path());
    let all = world.folders.list().await.expect("list");
    assert_eq!(all, [folder.clone(), other]);
    world.work(&folder, "round.rs");
    world.push(&folder).await.expect("push");
    let trashed = world.remove(&folder).await.expect("remove");
    assert_eq!(trashed.branch, one);
    let trash = world.folders.trash().await.expect("trash");
    assert_eq!(world.folders.restore(&trash[0]).await, Ok(folder));
    assert!(check_branch(&"x".repeat(241)).is_err());
}

/// Nobody can say which one a folder belongs to then.
#[tokio::test]
async fn two_branches_never_share_a_folder() {
    let world = World::new().await;
    let branch = format!("feat/{}/{}", "a".repeat(120), "b".repeat(120));
    let folder = world.create_for(&branch).await;
    let names = world.path("data/git/names/shop/pay");
    let name = folder.path().file_name().expect("name");
    std::fs::write(names.join(name), "feat/other").expect("write");

    let base = world.commit_of("remote", "main");
    let created = world.folders.create(&branch, &base).await;

    let taken = Taken::Path(folder.path().to_path_buf());
    assert_eq!(created, Err(GitError::Taken(taken)));
    assert_eq!(world.folders.list().await, Ok(vec![]));
}
