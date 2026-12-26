//! The settings for works that agents do by themselves.

use super::tests::{home, one, parse, problems, repo};
use super::*;
use crate::domain::Effort;

fn of_loop(rest: &str) -> LoopConfig {
    let config = parse(&format!("[loop]\n{rest}")).expect("should load");
    config.of_loop
}

#[test]
fn the_loop_has_limits_without_any_setting() {
    let usual = LoopConfig {
        agents: 2,
        waiting_prs: 2,
        minutes: 60,
        turns: 200,
        hours: 4,
        dollars: 20,
    };
    assert_eq!(parse("").expect("loads").of_loop, usual);
    assert_eq!(of_loop(""), usual);
}

#[test]
fn each_limit_of_the_loop_can_be_set() {
    let all = "agents = 1\nwaiting_prs = 3\nminutes = 30\nturns = 50\nhours = 2\ndollars = 5";
    let expected = LoopConfig {
        agents: 1,
        waiting_prs: 3,
        minutes: 30,
        turns: 50,
        hours: 2,
        dollars: 5,
    };
    assert_eq!(of_loop(all), expected);
}

/// A 0 could be meant as "no limit", so it isn't taken for anything.
#[test]
fn a_limit_of_the_loop_has_to_make_sense() {
    for (line, message) in [
        (
            "agents = 0",
            "\"agents\" must be a whole number from 1 to 20.",
        ),
        (
            "agents = 21",
            "\"agents\" must be a whole number from 1 to 20.",
        ),
        (
            "waiting_prs = -1",
            "\"waiting_prs\" must be a whole number from 1 to 100.",
        ),
        (
            "minutes = \"60\"",
            "\"minutes\" must be a whole number from 1 to 1440.",
        ),
        (
            "turns = 0",
            "\"turns\" must be a whole number from 1 to 10000.",
        ),
        (
            "hours = 0",
            "\"hours\" must be a whole number from 1 to 168.",
        ),
        (
            "dollars = 2.5",
            "\"dollars\" must be a whole number from 1 to 10000.",
        ),
        (
            "dollar = 2",
            "\"dollar\" is not a setting. Did you mean \"dollars\"?",
        ),
    ] {
        assert_eq!(
            problems(&format!("[loop]\n{line}")),
            one(2, message),
            "{line}"
        );
    }
    let message = "\"loop\" must be a table, like [loop].";
    assert_eq!(problems("loop = 2"), one(1, message));
}

#[test]
fn copilot_reviews_only_if_the_user_says_so() {
    let effort = |line: &str| {
        let config = parse(&repo(line)).expect("should load");
        config.repos[0].copilot_review
    };
    assert_eq!(effort(""), None);
    assert_eq!(effort("copilot_review = \"off\""), None);
    assert_eq!(effort("copilot_review = \"lite\""), Some(Effort::Lite));
    assert_eq!(
        effort("copilot_review = \"balanced\""),
        Some(Effort::Balanced)
    );
    let message = "\"copilot_review\" must be \"off\", \"lite\" or \"balanced\".";
    for wrong in ["\"max\"", "true"] {
        let line = format!("copilot_review = {wrong}");
        assert_eq!(problems(&repo(&line)), one(3, message), "{wrong}");
    }
}

#[test]
fn the_title_of_a_pull_request_is_a_pattern() {
    let title = |line: &str| {
        let config = parse(&repo(line)).expect("should load");
        config.repos[0].pr_title.clone()
    };
    assert_eq!(title(""), None);
    let pattern = "{type}: {title} ({key})";
    let line = format!("pr_title = \"{pattern}\"");
    assert_eq!(title(&line).as_deref(), Some(pattern));
    let parts = "\"pr_title\" can only have the parts {type}, {key} and {title}.";
    let same = "\"pr_title\" needs {title} or {key}, or all pull requests would have the same one.";
    for (wrong, message) in [
        ("{type}: {name}", parts),
        ("{title}}", parts),
        ("feat: something", same),
        ("", same),
    ] {
        let line = format!("pr_title = \"{wrong}\"");
        assert_eq!(problems(&repo(&line)), one(3, message), "{wrong}");
    }
    let message = "\"pr_title\" must fit on one line.";
    assert_eq!(
        problems(&repo("pr_title = \"{title}\\nx\"")),
        one(3, message)
    );
}

#[test]
fn the_template_of_a_pull_request_is_a_file_of_the_repo() {
    let template = |line: &str| {
        let config = parse(&repo(line)).expect("should load");
        config.repos[0].pr_template.clone()
    };
    assert_eq!(template(""), None);
    for path in ["docs/pr.md", "./docs/pr.md"] {
        let line = format!("pr_template = \"{path}\"");
        assert_eq!(template(&line).as_deref(), Some("docs/pr.md"));
    }
    let message = "\"pr_template\" must be the path of a file in the repo, like docs/pr.md.";
    for wrong in [
        "",
        " ",
        "/etc/pr.md",
        "../pr.md",
        "docs/../../pr.md",
        "docs/",
        "a\\nb",
    ] {
        let line = format!("pr_template = \"{wrong}\"");
        assert_eq!(problems(&repo(&line)), one(3, message), "{wrong}");
    }
}

#[test]
fn a_public_repo_tells_a_story_only_if_the_user_wants_that() {
    let tells = |line: &str| {
        let config = parse(&repo(line)).expect("should load");
        config.repos[0].public_story
    };
    assert!(!tells(""));
    assert!(tells("public_story = true"));
}

#[test]
fn the_column_for_reviews_can_be_named() {
    let text = repo("review_column = \" In Review \"");
    let config = Config::parse(&text, Some(home().path())).expect("should load");
    assert_eq!(config.repos[0].review_column.as_deref(), Some("In Review"));
    let message = "\"review_column\" must be the name of a column.";
    assert_eq!(problems(&repo("review_column = \" \"")), one(3, message));
}
