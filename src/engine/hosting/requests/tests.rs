//! Which agents may see the code of a repo that the user has in several folders.

use std::fs;

use tempfile::TempDir;

use super::*;

const CLAUDE: &str = "agents = [\"claude\"]";
const COPILOT: &str = "agents = [\"copilot\"]";
const BOTH: &str = "agents = [\"copilot\", \"claude\"]";

/// Which agent gets a work in `shop/pay` if these folders have it. The one called
/// `gone` is missing.
fn agent(folders: &[(&str, &str)], wanted: Option<&str>) -> Result<String, String> {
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
    let agent = agent_of(&config, repo_of(&config, "Shop/Pay")?, wanted);
    agent.map_err(|why| why.replace(&*real.to_string_lossy(), "~"))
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
    assert_eq!(agent(&two, Some("copilot")), Ok("copilot".into()));
}
