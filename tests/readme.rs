//! What the README promises about keys and commands.

use cruisectl::config::{Config, TokenFrom};
use cruisectl::ui::Cmd;
use cruisectl::ui::command;
use cruisectl::ui::key::display;
use cruisectl::ui::keymap::KeyMap;
use cruisectl::ui::pane::way_out::WayOut;

const README: &str = include_str!("../README.md");

/// The cells of the table with this heading, without the heading itself.
fn table(heading: &str) -> Vec<(&'static str, &'static str)> {
    let rows = README.lines().skip_while(|line| *line != heading).skip(2);
    let rows = rows.take_while(|line| line.starts_with('|'));
    let cells = |line: &'static str| {
        let mut cells = line.trim_matches('|').split(" | ").map(str::trim);
        (cells.next().expect("keys"), cells.next().expect("meaning"))
    };
    rows.map(cells).collect()
}

#[test]
fn the_keys_are_the_default_keys() {
    compare(&table("| Key | What it does |"));
}

#[test]
fn all_keys_for_panes_are_there() {
    let rows = table("| Key | What it does with panes |");
    compare(&rows);
    let keymap = KeyMap::default();
    let actions = keymap.bindings().iter().map(|binding| &binding.action);
    let panes = actions.filter(|action| action.group == "Panes").count();
    assert_eq!(rows.len(), panes);
}

fn compare(rows: &[(&str, &str)]) {
    let keymap = KeyMap::default();
    assert!(rows.len() > 10, "{rows:?}");

    for (keys, what) in rows {
        let mut bindings = keymap.bindings().iter();
        let binding = bindings.find(|binding| binding.action.description == *what);
        let binding = binding.unwrap_or_else(|| panic!("no action is called \"{what}\""));
        let real: Vec<_> = binding
            .keys
            .iter()
            .map(|k| format!("`{}`", display(k)))
            .collect();
        assert_eq!(*keys, real.join(" or "), "{what}");
    }
}

#[test]
fn the_commands_exist() {
    let rows = table("| Command | What it does |");
    assert!(rows.len() > 5, "{rows:?}");

    for typed in rows.iter().flat_map(|(commands, _)| commands.split(" or ")) {
        let cmd = command::parse(typed.trim_matches('`'));
        assert!(!matches!(cmd, Err(_) | Ok(Cmd::NotReady(_))), "{typed}");
    }
}

/// The first settings below a heading.
fn example(heading: &str) -> String {
    let lines = README.lines().skip_while(|line| *line != heading);
    let block = lines.skip_while(|line| *line != "```toml").skip(1);
    let block = block.take_while(|line| !line.starts_with("```"));
    block.flat_map(|line| [line, "\n"]).collect()
}

#[test]
fn the_example_for_own_keys_works() {
    let config = Config::parse(&example("### Your own keys"), None).expect("valid settings");
    assert!(config.keys.len() > 1, "{:?}", config.keys);
    KeyMap::with(&config.keys).expect("valid keys");

    let list = "src/ui/actions.rs";
    assert!(README.contains(&format!("]({list})")));
    let actions = std::fs::read_to_string(list).expect("the linked file");
    for name in config.keys.keys() {
        assert!(actions.contains(&format!("\"{name}\"")), "{name}");
    }
}

#[test]
fn the_example_for_the_way_out_works() {
    let config = Config::parse(&example("### Terminals"), None).expect("valid settings");
    let way_out = config.leave_terminal.expect("a key");
    assert_eq!(
        WayOut::parse(&way_out).map(WayOut::shown),
        Ok("Ctrl+g".into())
    );
}

#[test]
fn the_example_for_the_network_works() {
    let home = tempfile::tempdir().expect("temp dir");
    std::fs::create_dir_all(home.path().join("work/web")).expect("create");
    let text = example("## What agents and tests can reach");
    let config = Config::parse(&text, Some(home.path())).expect("valid settings");
    let network = &config.repos[0].network;
    assert!(!network.hosts.is_empty() && network.local_port.is_some());
}

#[test]
fn the_example_for_jira_works() {
    let config = Config::parse(&example("## Connect Jira"), None).expect("valid settings");
    assert_eq!(config.jira.expect("an account").board, Some(42));
}

#[test]
fn the_example_for_github_works() {
    let home = tempfile::tempdir().expect("temp dir");
    std::fs::create_dir_all(home.path().join("work/pay")).expect("create");
    let text = example("## Connect GitHub");
    let config = Config::parse(&text, Some(home.path())).expect("valid settings");
    assert_eq!(config.github.user.as_deref(), Some("alex"));
    assert_eq!(config.github.token, TokenFrom::Own);
    assert_eq!(config.github.ai_reviewers, ["review-helper"]);
    assert_eq!(config.repos[0].github.as_deref(), Some("shop/pay"));
}

#[test]
fn the_installation_uses_the_tested_versions() {
    assert!(README.contains("cargo install --locked --git https://github.com/"));
}
