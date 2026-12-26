use std::fs;

use tempfile::TempDir;

use super::*;
use crate::domain::work::{LoopLimits, LoopRules};

/// Two folders, and these settings about them.
fn settings(text: &str) -> Settings {
    let home = TempDir::new().expect("temp dir");
    for name in ["pay", "again"] {
        fs::create_dir(home.path().join(name)).expect("create");
    }
    let config = Config::parse(text, Some(home.path())).expect("should load");
    settings_of(&config)
}

fn repo(folder: &str, rest: &str) -> String {
    format!("[[repos]]\npath = \"~/{folder}\"\ngithub = \"shop/pay\"\n{rest}\n")
}

#[test]
fn the_limits_of_the_user_count_for_every_repo() {
    let rest = "waiting_prs = 4\nminutes = 30\nhours = 2\ndollars = 5";
    let text = format!("{}[loop]\nagents = 1\n{rest}", repo("pay", ""));
    let settings = settings(&text);
    let limits = LoopLimits {
        agents: 1,
        waiting_prs: 4,
    };
    assert_eq!(settings.limits, limits);
    let expected = LoopRules {
        ask_before_push: false,
        copilot: false,
        step_seconds: 30 * 60,
        seconds: 2 * 60 * 60,
        micro_dollars: 5_000_000,
    };
    assert_eq!(settings.rules_of("Shop/Pay"), expected);
}

#[test]
fn a_repo_has_rules_of_its_own() {
    let rest = "ask_before_push = true\ncopilot_review = \"lite\"";
    let rules = settings(&repo("pay", rest)).rules_of("shop/pay");
    assert!(rules.ask_before_push && rules.copilot);
}

/// Its folder may be missing for a moment, and then nobody knows what the user has
/// set for it.
#[test]
fn nothing_is_pushed_unasked_to_a_repo_without_settings() {
    let rules = settings(&repo("pay", "")).rules_of("shop/other");
    assert!(rules.ask_before_push && !rules.copilot);
}

#[test]
fn of_two_folders_of_a_repo_the_stricter_one_counts() {
    let (loose, strict) = ("copilot_review = \"lite\"", "ask_before_push = true");
    for (first, second) in [(loose, strict), (strict, loose)] {
        let text = [repo("pay", first), repo("again", second)].concat();
        let rules = settings(&text).rules_of("shop/pay");
        assert!(rules.ask_before_push && !rules.copilot);
    }
}

#[test]
fn a_missing_folder_of_a_repo_counts_as_the_strict_one() {
    let (loose, gone) = ("copilot_review = \"lite\"", repo("gone", ""));
    let rules = settings(&[repo("pay", loose), gone].concat()).rules_of("shop/pay");
    assert!(rules.ask_before_push && !rules.copilot);
}

/// Whoever waits for the end of a usage limit has to know whose it is.
#[test]
fn the_loop_knows_who_reviews() {
    let both = "agents = [\"claude\", \"opencode: openai/gpt-5\"]";
    let only = repo("again", "agents = [\"claude\"]").replace("shop/pay", "shop/only");
    let text = repo("pay", both) + &only;
    let settings = settings(&text);
    assert_eq!(settings.reviewer_of("Shop/Pay", "claude"), "opencode");
    assert_eq!(settings.reviewer_of("shop/pay", "opencode"), "claude");
    assert_eq!(settings.reviewer_of("shop/only", "claude"), "claude");
    assert_eq!(settings.reviewer_of("shop/other", "claude"), "claude");
}
