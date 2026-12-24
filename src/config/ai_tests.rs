use super::tests::{home, one, parse, problems, repo};
use super::*;

const USUAL: [&str; 3] = ["claude", "copilot", "opencode"];

fn allowed(text: &str, project: &str) -> Vec<String> {
    let config = parse(text).expect("loads");
    let entries = config.ai.allowed(project, &USUAL).into_iter();
    let entries = entries.map(|entry| match entry.model {
        Some(model) => format!("{}: {model}", entry.name),
        None => entry.name,
    });
    entries.collect()
}

#[test]
fn without_settings_every_known_program_may_write_stories() {
    assert_eq!(allowed("", "PAY"), USUAL);
    let config = parse("").expect("loads");
    assert_eq!(config.ai.stories("PAY"), AiStories::Create);
    // This list is about code, and the setup writes it for every repo.
    let text = repo("jira_projects = [\"PAY\"]\nagents = []");
    assert_eq!(allowed(&text, "PAY"), USUAL);
}

#[test]
fn the_user_picks_programs_and_a_repo_takes_some_away() {
    let ai = "[ai]\nprograms = [\"opencode: ollama/qwen3:8b\", \"claude\"]\n";
    assert_eq!(allowed(ai, "PAY"), ["opencode: ollama/qwen3:8b", "claude"]);
    assert_eq!(allowed("[ai]\nprograms = []\n", "PAY"), [""; 0]);

    let only = |agents: &str| {
        format!(
            "{ai}{}",
            repo(&format!("jira_projects = [\"PAY\"]\nagents = [{agents}]"))
        )
    };
    assert_eq!(allowed(&only("\"claude\""), "PAY"), ["claude"]);
    assert_eq!(allowed(&only("\"claude\""), "WEB").len(), 2);
    assert_eq!(
        allowed(&only("\"opencode: ollama/*\""), "PAY"),
        ["opencode: ollama/qwen3:8b"]
    );
    assert_eq!(allowed(&only("\"opencode: openai/*\""), "PAY"), [""; 0]);
    assert_eq!(allowed(&only("\"claude: opus\""), "PAY"), [""; 0]);
}

/// Such as on a disk that isn't plugged in.
#[test]
fn a_repo_without_its_folder_still_protects_its_project() {
    let text = "[[repos]]\npath = \"~/gone\"\njira_projects = [\"PAY\"]\nagents = [\"copilot\"]\n\
                ai_stories = \"draft\"\n";
    let config = parse(text).expect("loads");
    assert!(config.repos.is_empty());
    assert_eq!(config.ai.stories("PAY"), AiStories::Draft);
    assert_eq!(config.ai.stories("WEB"), AiStories::Create);
    assert_eq!(allowed(text, "PAY"), ["copilot"]);
}

#[test]
fn the_careful_one_of_two_repos_counts() {
    let folder = home();
    let entry = |path: &str, stories: &str| {
        format!(
            "[[repos]]\npath = \"~/{path}\"\njira_projects = [\"PAY\"]\nai_stories = \"{stories}\"\n"
        )
    };
    let text = entry("work/web", "create") + &entry("work/billing-api", "draft");
    let config = Config::parse(&text, Some(folder.path())).expect("loads");
    assert_eq!(config.ai.stories("pay"), AiStories::Draft);
}

#[test]
fn mistakes_in_the_ai_settings_are_named() {
    assert_eq!(
        problems("[ai]\nprograms = [\"gemini\"]\n"),
        one(
            2,
            "\"gemini\" can't write stories. Use claude, copilot or opencode."
        )
    );
    assert_eq!(
        problems("[ai]\nprogram = [\"claude\"]\n"),
        one(
            2,
            "\"program\" is not a setting. Did you mean \"programs\"?"
        )
    );
    assert_eq!(
        problems(&repo("ai_stories = \"ask\"")),
        one(3, "\"ai_stories\" must be \"create\" or \"draft\".")
    );
    assert_eq!(
        problems("ai = 1\n"),
        one(1, "\"ai\" must be a table, like [ai].")
    );
}
