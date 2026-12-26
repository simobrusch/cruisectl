//! Which agents may see the code of a repo that the user has in several folders.

use std::fs;

use tempfile::TempDir;

use super::*;

const CLAUDE: &str = "agents = [\"claude\"]";
const COPILOT: &str = "agents = [\"copilot\"]";
const BOTH: &str = "agents = [\"copilot\", \"claude\"]";

/// Does this with settings where these folders have `shop/pay`. The one called `gone` is
/// missing.
fn with<T>(
    folders: &[(&str, &str)],
    ask: impl FnOnce(&Config) -> Result<T, String>,
) -> Result<T, String> {
    let home = TempDir::new().expect("temp dir");
    for name in ["pay", "again"] {
        fs::create_dir(home.path().join(name)).expect("create");
    }
    let repos = folders.iter().map(|(folder, rest)| {
        format!("[[repos]]\npath = \"~/{folder}\"\ngithub = \"shop/pay\"\n{rest}\n")
    });
    let text: String = repos.collect();
    let config = Config::parse(&text, Some(home.path())).expect("should load");
    let real = home.path().canonicalize().expect("a folder");
    ask(&config).map_err(|why| why.replace(&*real.to_string_lossy(), "~"))
}

fn agent(folders: &[(&str, &str)], wanted: Option<&str>) -> Result<String, String> {
    with(folders, |config| {
        agent_of(config, repo_of(config, "Shop/Pay")?, wanted)
    })
}

fn model(folders: &[(&str, &str)]) -> Result<Option<String>, String> {
    model_for("claude", folders)
}

fn model_for(agent: &str, folders: &[(&str, &str)]) -> Result<Option<String>, String> {
    with(folders, |config| {
        model_of(config, repo_of(config, "Shop/Pay")?, agent)
    })
}

/// Not the one that comes first in the settings.
#[test]
fn an_agent_sees_the_code_only_if_all_folders_of_the_repo_allow_it() {
    let refusal = "Your settings don't allow claude in ~/again, which has shop/pay too. Add it to \
        \"agents\" there.";
    let (yes, no) = (("pay", CLAUDE), ("again", COPILOT));
    for folders in [[yes, no], [no, yes]] {
        let result = agent(&folders, Some("claude"));
        assert_eq!(result, Err(refusal.into()));
    }
    let nobody = agent(&[yes, ("again", "")], None);
    assert_eq!(nobody, Err(refusal.into()));

    let both = [("pay", BOTH), ("again", CLAUDE)];
    assert_eq!(agent(&both, None), Ok("claude".into()));
    assert_eq!(agent(&both, Some("claude")), Ok("claude".into()));
}

#[test]
fn a_missing_folder_of_the_repo_has_a_say_too() {
    let refusal = "Your settings don't allow claude in ~/gone, which has shop/pay too. Add it to \
        \"agents\" there.";
    let strict = [("pay", CLAUDE), ("gone", COPILOT)];
    assert_eq!(agent(&strict, None), Err(refusal.into()));
    let loose = [("pay", CLAUDE), ("gone", BOTH)];
    assert_eq!(agent(&loose, None), Ok("claude".into()));
}

#[test]
fn folders_of_a_repo_that_name_different_agents_leave_it_to_the_user() {
    let named = |name: &str| format!("{BOTH}\nagent = \"{name}\"");
    let (claude, copilot) = (named("claude"), named("copilot"));

    let one = [("pay", BOTH), ("again", &*claude)];
    assert_eq!(agent(&one, None), Ok("claude".into()));

    let two = [("pay", &*copilot), ("again", &*claude)];
    let refusal = "Your settings name several agents for shop/pay. Name the same \"agent\" in \
        all folders of it.";
    assert_eq!(agent(&two, None), Err(refusal.into()));
    assert_eq!(agent(&two, Some("claude")), Ok("claude".into()));
}

#[test]
fn only_claude_code_and_opencode_can_work_by_themselves() {
    let opencode = "agents = [\"opencode: openai/gpt-5\"]";
    assert_eq!(agent(&[("pay", opencode)], None), Ok("opencode".into()));

    let refusal = "copilot can't work on a story by itself yet, only claude or opencode can.";
    for wanted in [None, Some("copilot")] {
        let result = agent(&[("pay", COPILOT)], wanted);
        assert_eq!(result, Err(refusal.into()));
    }
    let named = format!("{BOTH}\nagent = \"copilot\"");
    assert_eq!(agent(&[("pay", &named)], None), Err(refusal.into()));
}

/// A step has one model, and every folder has to allow it.
#[test]
fn the_model_is_the_one_that_all_folders_allow() {
    let (opus, sonnet) = (
        "agents = [\"claude: opus\"]",
        "agents = [\"claude: sonnet\"]",
    );
    let start = "agents = [\"claude: op*\"]";
    let both = "agents = [\"claude: opus\", \"claude: sonnet\"]";
    let any = "agents = [\"claude: opus\", \"claude\"]";

    assert_eq!(model(&[("pay", CLAUDE), ("gone", any)]), Ok(None));
    for other in [CLAUDE, opus, start, both] {
        for folders in [
            [("pay", opus), ("gone", other)],
            [("pay", other), ("again", opus)],
        ] {
            assert_eq!(model(&folders), Ok(Some("opus".into())), "{other}");
        }
    }

    let refusal = "Your settings name no single model of claude for shop/pay. Name the same one \
        in all folders of it, like agents = [\"claude: opus\"].";
    for folders in [
        &[("pay", opus), ("again", sonnet)][..],
        &[("pay", start), ("again", CLAUDE)],
        &[("pay", both)],
    ] {
        assert_eq!(model(folders), Err(refusal.into()), "{folders:?}");
    }
}

/// It has no usual one, so a step would fail without it.
#[test]
fn opencode_needs_a_model_in_the_settings() {
    let full = "agents = [\"opencode: openai/gpt-5\"]";
    let any = "agents = [\"opencode\"]";
    let both = "agents = [\"opencode\", \"opencode: openai/gpt-5\"]";
    let pattern = "agents = [\"opencode: openai/*\"]";
    for folders in [
        &[("pay", full)][..],
        &[("pay", any), ("gone", full)],
        &[("pay", both), ("again", any)],
        &[("pay", pattern), ("again", full)],
    ] {
        let model = model_for("opencode", folders);
        assert_eq!(model, Ok(Some("openai/gpt-5".into())), "{folders:?}");
    }

    let refusal = "Your settings name no single model of opencode for shop/pay. Name the same \
        one in all folders of it, like agents = [\"opencode: anthropic/claude-sonnet-5\"].";
    for settings in [any, pattern] {
        let model = model_for("opencode", &[("pay", settings)]);
        assert_eq!(model, Err(refusal.into()), "{settings}");
    }
}
